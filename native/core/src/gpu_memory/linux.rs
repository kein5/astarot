//! Linux: NVIDIA through `nvidia-smi`, other GPUs through the DRM driver (sysfs and fdinfo).

use super::parse;
use super::{AppUsage, FAILED, Gpu, Part, ProcessRow, UNSUPPORTED, Unread, app_processes};
use astarot_ops::process::{Keep, run};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How long `nvidia-smi` may take. A hung driver must not keep the reading forever.
const NVIDIA_TIMEOUT: Duration = Duration::from_secs(3);
/// More than `nvidia-smi` ever writes for a few GPUs and processes; more is not trusted.
const OUTPUT_LIMIT: usize = 64 * 1024;

pub(super) fn processes() -> Vec<ProcessRow> {
    let Ok(entries) = fs::read_dir("/proc") else { return Vec::new() };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            let pid: u32 = name.to_str()?.parse().ok()?;
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let (pid, executable, parent) = parse::proc_stat(&stat)?;
            Some(ProcessRow { pid, parent, executable })
        })
        .collect()
}

/// Runs `nvidia-smi` with `args`; `None` when it is missing, fails, takes too long or writes
/// more than [`OUTPUT_LIMIT`]. Its output is read while it runs: read only after its end, more
/// than the pipe holds would stop it until the time-out (#1348).
fn nvidia_smi(args: &[&str]) -> Option<String> {
    let mut command = Command::new("nvidia-smi");
    // Under the AppImage, the host's environment rather than the GUI's (#924, item 22).
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    command.args(args);
    let output = run(command, Keep::First(OUTPUT_LIMIT), Keep::Nothing, NVIDIA_TIMEOUT).ok()?;
    if !output.status.success() || output.stdout.truncated {
        return None;
    }
    String::from_utf8(output.stdout.bytes).ok()
}

fn nvidia(app: &HashMap<u32, Part>) -> Vec<Gpu> {
    let Some(gpus) = nvidia_smi(&["--query-gpu=pci.bus_id,name,memory.total,memory.used", "--format=csv,noheader,nounits"]) else { return Vec::new() };
    let gpus = parse::nvidia_gpus(&gpus);
    if gpus.is_empty() {
        return Vec::new();
    }
    let mut usage: HashMap<String, AppUsage> = HashMap::new();
    let processes = nvidia_smi(&["--query-compute-apps=gpu_bus_id,pid,used_memory", "--format=csv,noheader,nounits"]).unwrap_or_default();
    for (device, pid, bytes) in parse::nvidia_processes(&processes) {
        if let Some(part) = app.get(&pid) {
            usage.entry(device).or_default().add(*part, bytes);
        }
    }
    // `nvidia-smi` does not say whether a GPU is integrated: its size tells, as before.
    gpus.into_iter()
        .map(|(device, name, total, used)| Gpu { name, total, used, app: usage.remove(&device).unwrap_or_default(), app_shared: None, integrated: super::integrated(None, total) })
        .collect()
}

fn read_number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The PCI address of a DRM card (`PCI_SLOT_NAME` in its device's uevent).
fn card_address(device: &Path) -> Option<String> {
    let uevent = fs::read_to_string(device.join("uevent")).ok()?;
    uevent.lines().find_map(|line| line.strip_prefix("PCI_SLOT_NAME=")).and_then(parse::pci_address)
}

/// The VRAM each of the app's processes holds through DRM, by PCI address. A client open
/// under several file descriptors (or shared with a child) counts once.
fn drm_usage(app: &HashMap<u32, Part>) -> HashMap<String, AppUsage> {
    let mut seen: HashSet<(String, u64)> = HashSet::new();
    let mut usage: HashMap<String, AppUsage> = HashMap::new();
    for (pid, part) in app {
        let Ok(files) = fs::read_dir(format!("/proc/{pid}/fdinfo")) else { continue };
        for file in files.flatten() {
            let Ok(text) = fs::read_to_string(file.path()) else { continue };
            let Some(client) = parse::fdinfo(&text) else { continue };
            if seen.insert((client.device.clone(), client.client)) {
                usage.entry(client.device).or_default().add(*part, client.vram);
            }
        }
    }
    usage
}

/// A PCI device's ids, as sysfs gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PciIds {
    vendor: u32,
    device: u32,
    revision: u32,
}

const AMD: u32 = 0x1002;

fn pci_ids(device: &Path) -> Option<PciIds> {
    let read = |file: &str| parse::sysfs_hex(&fs::read_to_string(device.join(file)).ok()?);
    Some(PciIds { vendor: read("vendor")?, device: read("device")?, revision: read("revision")? })
}

/// libdrm's table of AMD GPUs, which Mesa names them from.
const AMDGPU_IDS: &[&str] = &["/usr/share/libdrm/amdgpu.ids"];
/// The PCI ID list, where the distributions keep it: hwdata's (Arch, Fedora; Debian and Ubuntu
/// link it to pciutils'), pciutils', and an older place.
const PCI_IDS: &[&str] = &["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"];

/// A PCI device's name: libdrm's for an AMD GPU (by device and revision, as Mesa names it), else
/// the PCI ID list's, from the first of the files that names it. `None` when none does.
fn pci_name(ids: PciIds, amdgpu_ids: &[&str], pci_ids: &[&str]) -> Option<String> {
    let read = |file: &&str| fs::read(file).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let from_libdrm = || amdgpu_ids.iter().find_map(|file| parse::amdgpu_ids_name(&read(file)?, ids.device, ids.revision));
    (ids.vendor == AMD).then(from_libdrm).flatten().or_else(|| pci_ids.iter().find_map(|file| parse::pci_ids_name(&read(file)?, ids.vendor, ids.device)))
}

/// [`pci_name`] from the system's lists, looked up once per device while the app runs: the PCI
/// ID list is over a megabyte, and the flow panel reads the GPUs every 2 s.
fn system_name(ids: PciIds) -> Option<String> {
    static NAMES: OnceLock<Mutex<HashMap<PciIds, Option<String>>>> = OnceLock::new();
    let names = NAMES.get_or_init(Mutex::default);
    if let Some(name) = names.lock().unwrap().get(&ids) {
        return name.clone();
    }
    let name = pci_name(ids, AMDGPU_IDS, PCI_IDS);
    names.lock().unwrap().insert(ids, name.clone());
    name
}

/// Whether an amdgpu card is integrated in the processor (an APU): amdgpu gives an APU, and only
/// an APU, a sensor for the voltage of the processor's northbridge (`in1_label` is `vddnb` in its
/// hwmon). The label is read without waking the GPU. `None` when no such sensor is there, as on
/// a separate GPU, or an APU whose driver has power management off (no hwmon): the size tells.
fn amdgpu_apu(device: &Path) -> Option<bool> {
    let sensors = fs::read_dir(device.join("hwmon")).ok()?;
    sensors.flatten().any(|sensor| fs::read_to_string(sensor.path().join("in1_label")).is_ok_and(|label| label.trim() == "vddnb")).then_some(true)
}

/// GPUs whose driver reports VRAM in sysfs (`mem_info_vram_total`, which only amdgpu writes) under
/// `root` (`/sys/class/drm`). NVIDIA's are read through `nvidia-smi` instead, so they are left out
/// here. `name_of` names a card without a product name (an APU has none) by its PCI ids, else it
/// is named after the card.
fn drm_cards(root: &Path, app: &HashMap<u32, Part>, nvidia_found: bool, name_of: &dyn Fn(PciIds) -> Option<String>) -> Vec<Gpu> {
    let Ok(cards) = fs::read_dir(root) else { return Vec::new() };
    let mut names: Vec<String> = cards.flatten().filter_map(|c| c.file_name().into_string().ok()).filter(|n| n.strip_prefix("card").is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()))).collect();
    names.sort();
    let mut usage: Option<HashMap<String, AppUsage>> = None;
    let mut found = Vec::new();
    for card in names {
        let device = root.join(&card).join("device");
        let vendor = fs::read_to_string(device.join("vendor")).unwrap_or_default();
        if nvidia_found && vendor.trim() == "0x10de" {
            continue;
        }
        let Some(total) = read_number(&device.join("mem_info_vram_total")) else { continue };
        let total = (total > 0).then_some(total);
        let address = card_address(&device);
        let app_usage = match &address {
            Some(address) => usage.get_or_insert_with(|| drm_usage(app)).remove(address).unwrap_or_default(),
            None => AppUsage::default(),
        };
        let name = fs::read_to_string(device.join("product_name")).ok().and_then(|name| parse::device_name(&name)).or_else(|| pci_ids(&device).and_then(name_of));
        found.push(Gpu {
            name: name.unwrap_or(card),
            total,
            used: read_number(&device.join("mem_info_vram_used")),
            app: app_usage,
            app_shared: None,
            integrated: super::integrated(amdgpu_apu(&device), total),
        });
    }
    found
}

fn drm(app: &HashMap<u32, Part>, nvidia_found: bool) -> Vec<Gpu> {
    drm_cards(Path::new("/sys/class/drm"), app, nvidia_found, &system_name)
}

pub(super) fn read(root: u32) -> Result<Vec<Gpu>, Unread> {
    let rows = processes();
    if rows.is_empty() {
        return Err(FAILED);
    }
    let app = app_processes(&rows, root);
    let mut gpus = nvidia(&app);
    let nvidia_found = !gpus.is_empty();
    gpus.extend(drm(&app, nvidia_found));
    if gpus.is_empty() { Err(UNSUPPORTED) } else { Ok(gpus) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const GIB: u64 = 1 << 30;

    /// A stand-in for `/sys/class/drm` and the lists of names, as the drivers and the
    /// distributions write them.
    struct Sysfs {
        dir: tempfile::TempDir,
    }

    impl Sysfs {
        fn new() -> Self {
            let machine = Self { dir: tempfile::tempdir().unwrap() };
            fs::create_dir_all(machine.drm()).unwrap();
            machine
        }

        fn drm(&self) -> PathBuf {
            self.dir.path().join("class/drm")
        }

        fn write(&self, file: &str, text: &str) -> PathBuf {
            let path = self.dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        /// An amdgpu card: its PCI ids, its VRAM and the labels of its hwmon's voltage sensors.
        fn card(&self, card: &str, (vendor, device, revision): (u32, u32, u32), vram: u64, sensors: &[&str]) {
            let at = |file: &str| format!("class/drm/{card}/device/{file}");
            self.write(&at("vendor"), &format!("0x{vendor:04x}\n"));
            self.write(&at("device"), &format!("0x{device:04x}\n"));
            self.write(&at("revision"), &format!("0x{revision:02x}\n"));
            self.write(&at("mem_info_vram_total"), &format!("{vram}\n"));
            self.write(&at("mem_info_vram_used"), "195035136\n");
            for (index, label) in sensors.iter().enumerate() {
                self.write(&at(&format!("hwmon/hwmon3/in{index}_label")), &format!("{label}\n"));
            }
        }

        fn read(&self) -> Vec<Gpu> {
            let amdgpu_ids = self.dir.path().join("libdrm/amdgpu.ids");
            let pci_ids = self.dir.path().join("hwdata/pci.ids");
            let (amdgpu_ids, pci_ids) = (amdgpu_ids.to_str().unwrap(), pci_ids.to_str().unwrap());
            drm_cards(&self.drm(), &HashMap::new(), false, &|ids| pci_name(ids, &[amdgpu_ids], &["/nonexistent/pci.ids", pci_ids]))
        }
    }

    const AMDGPU_IDS: &str = "# List of AMDGPU IDs\n\n1.0.0\n1681,\tC8,\tAMD Radeon 680M\n13C0,\tC1,\tAMD Radeon Graphics\n";
    const PCI_IDS: &str = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t13c0  Granite Ridge [Radeon 610M]\n\t1681  Rembrandt [Radeon 680M]\n\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]\n";

    /// An APU whose firmware gives its GPU 2 GiB of the main memory (a Ryzen 9000's Radeon 610M),
    /// beside a separate 24 GiB GPU, as amdgpu shows them in sysfs.
    fn apu_and_separate() -> Sysfs {
        let machine = Sysfs::new();
        machine.write("libdrm/amdgpu.ids", AMDGPU_IDS);
        machine.write("hwdata/pci.ids", PCI_IDS);
        machine.card("card0", (AMD, 0x13c0, 0xc9), 2 * GIB, &["vddgfx", "vddnb"]);
        machine.card("card1", (AMD, 0x744c, 0xc8), 24 * GIB, &["vddgfx"]);
        machine.write("class/drm/card1/device/product_name", "AMD Radeon RX 7900 XTX\n");
        // A connector of the card, not a card.
        machine.write("class/drm/card1-DP-1/status", "connected\n");
        machine
    }

    #[test]
    fn an_apu_is_integrated_whatever_memory_the_firmware_gives_it() {
        let gpus = apu_and_separate().read();
        let seen: Vec<_> = gpus.iter().map(|gpu| (gpu.name.as_str(), gpu.total, gpu.integrated)).collect();
        assert_eq!(seen, [("Granite Ridge [Radeon 610M]", Some(2 * GIB), true), ("AMD Radeon RX 7900 XTX", Some(24 * GIB), false)]);
        assert_eq!(super::super::largest_separate(&gpus).map(|gpu| gpu.name.as_str()), Some("AMD Radeon RX 7900 XTX"));
    }

    #[test]
    fn a_pc_with_only_an_apu_has_no_separate_gpu() {
        let machine = Sysfs::new();
        machine.card("card0", (AMD, 0x13c0, 0xc9), 2 * GIB, &["vddgfx", "vddnb"]);
        let gpus = machine.read();
        assert_eq!(gpus.iter().map(|gpu| gpu.integrated).collect::<Vec<_>>(), [true]);
        assert_eq!(super::super::largest_separate(&gpus), None, "no line is drawn for the APU's 2 GiB");
    }

    #[test]
    fn without_the_apu_sensor_the_size_tells() {
        let machine = Sysfs::new();
        machine.write("libdrm/amdgpu.ids", AMDGPU_IDS);
        // An APU whose driver has power management off (no hwmon), with 512 MiB of its own.
        machine.card("card0", (AMD, 0x1681, 0xc8), 512 << 20, &[]);
        // A separate GPU with no sensor, and no name in any list.
        machine.card("card1", (AMD, 0x7480, 0xc0), 8 * GIB, &[]);
        let seen: Vec<_> = machine.read().into_iter().map(|gpu| (gpu.name, gpu.integrated)).collect();
        assert_eq!(seen, [("AMD Radeon 680M".to_owned(), true), ("card1".to_owned(), false)]);
    }

    #[test]
    fn libdrm_names_an_amd_gpu_before_the_pci_id_list() {
        let machine = Sysfs::new();
        machine.write("libdrm/amdgpu.ids", AMDGPU_IDS);
        machine.write("hwdata/pci.ids", PCI_IDS);
        machine.card("card0", (AMD, 0x1681, 0xc8), 512 << 20, &["vddgfx", "vddnb"]);
        assert_eq!(machine.read()[0].name, "AMD Radeon 680M");
        // Another revision of the same device is named from the PCI ID list.
        let other = Sysfs::new();
        other.write("libdrm/amdgpu.ids", AMDGPU_IDS);
        other.write("hwdata/pci.ids", PCI_IDS);
        other.card("card0", (AMD, 0x1681, 0xc9), 512 << 20, &["vddgfx", "vddnb"]);
        assert_eq!(other.read()[0].name, "Rembrandt [Radeon 680M]");
    }
}
