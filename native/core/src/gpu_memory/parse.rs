//! The text the platforms answer with, read without touching the platform, so that every OS
//! can test it.

/// An adapter's LUID as the performance counters write it: `(high, low)`.
pub type Luid = (u32, u32);

fn unsigned_hex(digits: &str) -> Option<u32> {
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

fn hex(text: &str) -> Option<u32> {
    unsigned_hex(text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))?)
}

/// `luid_0x00000000_0x0000D1A3_phys_0` (a `GPU Adapter Memory` instance).
pub fn pdh_adapter(instance: &str) -> Option<Luid> {
    let mut parts = instance.split('_');
    if parts.next()? != "luid" {
        return None;
    }
    Some((hex(parts.next()?)?, hex(parts.next()?)?))
}

/// `pid_1234_luid_0x00000000_0x0000D1A3_phys_0` (a `GPU Process Memory` instance).
pub fn pdh_process(instance: &str) -> Option<(u32, Luid)> {
    let rest = instance.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    if !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((pid.parse().ok()?, pdh_adapter(rest)?))
}

/// `/proc/<pid>/stat`: `(pid, name, parent)`. The name sits in parentheses and may hold
/// spaces and parentheses itself, so the fields after it are found from the last `)`.
pub fn proc_stat(text: &str) -> Option<(u32, String, u32)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let pid = text[..open].trim().parse().ok()?;
    let name = text.get(open + 1..close)?.to_owned();
    let mut rest = text[close + 1..].split_whitespace();
    let _state = rest.next()?;
    let parent = rest.next()?.parse().ok()?;
    Some((pid, name, parent))
}

/// A PCI address as `0000:01:00.0`, whatever the width of its domain (`nvidia-smi` writes
/// eight digits).
pub fn pci_address(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let (domain, rest) = text.split_once(':')?;
    let domain = u32::from_str_radix(domain, 16).ok()?;
    let valid = matches!(rest.as_bytes(), [a, b, b':', c, d, b'.', e] if [a, b, c, d, e].iter().all(|v| v.is_ascii_hexdigit()));
    valid.then(|| format!("{domain:04x}:{rest}"))
}

/// A number sysfs writes in hex, as a PCI device's `vendor`, `device` and `revision` (`0x1002`).
pub fn sysfs_hex(text: &str) -> Option<u32> {
    hex(text.trim())
}

/// A GPU's name as it may be shown: without control characters, at most 128 characters, and
/// `None` when nothing is left.
pub fn device_name(text: &str) -> Option<String> {
    let name: String = text.chars().filter(|c| !c.is_control()).skip_while(|c| c.is_whitespace()).take(128).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name libdrm's table of AMD GPUs (`amdgpu.ids`) gives a PCI device and revision, as Mesa
/// names the GPU: lines of `<device>,\t<revision>,\t<name>` in hex, `1681,\tC8,\tAMD Radeon
/// 680M`.
pub fn amdgpu_ids_name(text: &str, device: u32, revision: u32) -> Option<String> {
    text.lines().find_map(|line| {
        let mut fields = line.splitn(3, ',');
        let (row_device, row_revision, name) = (fields.next()?, fields.next()?, fields.next()?);
        let matches = unsigned_hex(row_device.trim())? == device && unsigned_hex(row_revision.trim())? == revision;
        matches.then(|| device_name(name)).flatten()
    })
}

/// The name the PCI ID list (`pci.ids`, of pciutils and hwdata) gives a device of a vendor:
/// within the vendor's line (`1002  Advanced Micro Devices, Inc. [AMD/ATI]`), the device's line
/// indented by one tab (`\t13c0  Granite Ridge [Radeon 610M]`).
pub fn pci_ids_name(text: &str, vendor: u32, device: u32) -> Option<String> {
    let (vendor, device) = (format!("{vendor:04x}"), format!("{device:04x}"));
    let lines = text.lines().skip_while(|line| line.split_once("  ").is_none_or(|(id, _)| !id.eq_ignore_ascii_case(&vendor))).skip(1);
    for line in lines {
        // The next vendor, or the list of device classes at the end, ends the vendor's devices.
        if !line.starts_with('\t') && !line.starts_with('#') && !line.trim().is_empty() {
            return None;
        }
        let Some((id, name)) = line.strip_prefix('\t').and_then(|row| row.split_once("  ")) else { continue };
        if id.eq_ignore_ascii_case(&device) && let Some(name) = device_name(name) {
            return Some(name);
        }
    }
    None
}

/// One DRM client of a process (`/proc/<pid>/fdinfo/<fd>`): which GPU, which client (one
/// client may be open under several file descriptors) and the VRAM it holds, in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrmClient {
    pub device: String,
    pub client: u64,
    pub vram: u64,
}

fn size(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let value: u64 = words.next()?.parse().ok()?;
    let scale = match words.next() {
        None => 1,
        Some("KiB") => 1 << 10,
        Some("MiB") => 1 << 20,
        Some("GiB") => 1 << 30,
        Some(_) => return None,
    };
    value.checked_mul(scale)
}

/// An fdinfo file of a DRM client; `None` for any other file descriptor.
pub fn fdinfo(text: &str) -> Option<DrmClient> {
    let (mut device, mut client, mut vram) = (None, None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        match key.trim() {
            "drm-pdev" => device = pci_address(value),
            "drm-client-id" => client = value.trim().parse().ok(),
            // amdgpu writes drm-memory-vram; xe and i915 write drm-total-vram0 / drm-resident-vram0.
            "drm-memory-vram" | "drm-resident-vram0" => vram = size(value),
            _ => {}
        }
    }
    Some(DrmClient { device: device?, client: client?, vram: vram? })
}

/// A GPU from `nvidia-smi --query-gpu=pci.bus_id,name,memory.total,memory.used
/// --format=csv,noheader,nounits`: `(address, name, total, used)`, memory in bytes.
pub fn nvidia_gpus(csv: &str) -> Vec<(String, String, Option<u64>, Option<u64>)> {
    csv.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            let [bus, name, total, used] = fields.as_slice() else { return None };
            let name = name.chars().filter(|c| !c.is_control()).take(128).collect::<String>();
            let name = name.trim();
            (!name.is_empty()).then_some(())?;
            Some((pci_address(bus)?, name.to_owned(), mib(total), mib(used)))
        })
        .collect()
}

/// A process from `nvidia-smi --query-compute-apps=gpu_bus_id,pid,used_memory
/// --format=csv,noheader,nounits`: `(address, pid, bytes)`.
pub fn nvidia_processes(csv: &str) -> Vec<(String, u32, u64)> {
    csv.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            let [bus, pid, used] = fields.as_slice() else { return None };
            Some((pci_address(bus)?, pid.parse().ok()?, mib(used)?))
        })
        .collect()
}

/// `nvidia-smi` writes MiB, or `[N/A]` / `[Not Supported]` when it cannot tell.
fn mib(text: &str) -> Option<u64> {
    text.parse::<u64>().ok()?.checked_mul(1 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_suffix_has_fixed_separators_and_hex_digits() {
        for bad in ["0:::::::0", "0:00.11:2", "0:0:011.2", "0:00:11.x", "0:00:11.00"] {
            assert_eq!(pci_address(bad), None, "{bad}");
        }
        assert_eq!(pci_address("0:AB:CD.E").as_deref(), Some("0000:ab:cd.e"));
    }

    #[test]
    fn device_names_ignore_controls_and_padding() {
        assert!(nvidia_gpus("0:00:00.0,\0  \0,2,1").is_empty());
        assert_eq!(nvidia_gpus("0:00:00.0,\0 GPU \0,2,1")[0].1, "GPU");
        assert_eq!(device_name(&format!("\0{}{}", " ".repeat(128), "猫".repeat(129))), Some("猫".repeat(128)));
    }

    #[test]
    fn device_and_performance_counter_ids_do_not_accept_signs() {
        for sign in ["+", "-"] {
            assert_eq!(sysfs_hex(&format!("0x{sign}a")), None);
            assert_eq!(amdgpu_ids_name(&format!("{sign}A,1,GPU"), 10, 1), None);
            assert_eq!(amdgpu_ids_name(&format!("A,{sign}1,GPU"), 10, 1), None);
            assert_eq!(pdh_process(&format!("pid_{sign}1_luid_0x2_0X3")), None);
            assert_eq!(pdh_process(&format!("pid_1_luid_0x{sign}2_0X3")), None);
            assert_eq!(pdh_process(&format!("pid_1_luid_0x2_0X{sign}3")), None);
        }
    }

    #[test]
    fn pci_names_skip_empty_matches_but_stop_at_the_next_vendor() {
        let rows = "ABCD  Vendor\n\t00AF  \0 \n\t00af  GPU\n1234  Other\n\t00be  Wrong";
        assert_eq!(pci_ids_name(rows, 0xabcd, 0xaf).as_deref(), Some("GPU"));
        assert_eq!(pci_ids_name(rows, 0xabcd, 0xbe), None);
    }

    #[test]
    fn performance_counter_instances() {
        assert_eq!(pdh_adapter("luid_0x00000000_0x0000D1A3_phys_0"), Some((0, 0xD1A3)));
        assert_eq!(pdh_adapter("luid_0x00000001_0x0000d1a3_phys_1"), Some((1, 0xD1A3)));
        assert_eq!(pdh_adapter("pid_4_luid_0x00000000_0x0000D1A3_phys_0"), None);
        assert_eq!(pdh_adapter("luid_00000000_0x0000D1A3_phys_0"), None);
        assert_eq!(pdh_process("pid_1234_luid_0x00000000_0x0000D1A3_phys_0"), Some((1234, (0, 0xD1A3))));
        assert_eq!(pdh_process("pid_x_luid_0x00000000_0x0000D1A3_phys_0"), None);
        assert_eq!(pdh_process("_Total"), None);
    }

    #[test]
    fn proc_stat_names_may_hold_spaces_and_parentheses() {
        assert_eq!(proc_stat("1234 (speech) S 1000 1234 1000 0 -1"), Some((1234, "speech".into(), 1000)));
        assert_eq!(proc_stat("77 (a (b) c) R 5 77 5"), Some((77, "a (b) c".into(), 5)));
        assert_eq!(proc_stat("77 (cut"), None);
        assert_eq!(proc_stat(""), None);
    }

    #[test]
    fn pci_addresses_compare_whatever_the_domain_width() {
        assert_eq!(pci_address("00000000:01:00.0").as_deref(), Some("0000:01:00.0"));
        assert_eq!(pci_address("0000:0A:00.0\n").as_deref(), Some("0000:0a:00.0"));
        assert_eq!(pci_address("01:00.0"), None);
        assert_eq!(pci_address("zz:01:00.0"), None);
    }

    #[test]
    fn drm_clients_from_fdinfo() {
        let amd = "pos:\t0\nflags:\t02100002\ndrm-driver:\tamdgpu\ndrm-pdev:\t0000:03:00.0\ndrm-client-id:\t42\ndrm-memory-vram:\t524288 KiB\ndrm-memory-gtt:\t2048 KiB\n";
        assert_eq!(fdinfo(amd), Some(DrmClient { device: "0000:03:00.0".into(), client: 42, vram: 512 << 20 }));
        let xe = "drm-driver:\txe\ndrm-pdev:\t0000:00:02.0\ndrm-client-id:\t7\ndrm-total-vram0:\t64 MiB\ndrm-resident-vram0:\t32 MiB\n";
        assert_eq!(fdinfo(xe).map(|c| c.vram), Some(32 << 20));
        // A file descriptor that is not a DRM client, or a client that holds no VRAM.
        assert_eq!(fdinfo("pos:\t0\nflags:\t02\n"), None);
        assert_eq!(fdinfo("drm-pdev:\t0000:03:00.0\ndrm-client-id:\t1\ndrm-memory-gtt:\t1 KiB\n"), None);
        assert_eq!(fdinfo("drm-pdev:\t0000:03:00.0\ndrm-client-id:\t1\ndrm-memory-vram:\t1 TiB\n"), None);
    }

    #[test]
    fn sysfs_writes_its_ids_in_hex() {
        assert_eq!(sysfs_hex("0x1002\n"), Some(0x1002));
        assert_eq!(sysfs_hex("0xc9\n"), Some(0xc9));
        assert_eq!(sysfs_hex("1002"), None);
        assert_eq!(sysfs_hex(""), None);
    }

    #[test]
    fn names_lose_control_characters_and_blanks() {
        assert_eq!(device_name(" AMD Radeon 610M\n").as_deref(), Some("AMD Radeon 610M"));
        assert_eq!(device_name("a\u{1b}[31mb").as_deref(), Some("a[31mb"));
        assert_eq!(device_name(" \n"), None);
        assert_eq!(device_name(&"x".repeat(300)).map(|name| name.len()), Some(128));
    }

    #[test]
    fn libdrm_names_an_amd_gpu_by_its_device_and_revision() {
        let ids = "# List of AMDGPU IDs\n#\n# Syntax:\n# device_id,\trevision_id,\tproduct_name\n\n1.0.0\n13C0,\tC1,\tAMD Radeon Graphics\n164E,\tC1,\tAMD Radeon 610M\n1681,\tC8,\tAMD Radeon 680M\n";
        assert_eq!(amdgpu_ids_name(ids, 0x164e, 0xc1).as_deref(), Some("AMD Radeon 610M"));
        assert_eq!(amdgpu_ids_name(ids, 0x1681, 0xc8).as_deref(), Some("AMD Radeon 680M"));
        // Another revision of a device in the table is another GPU: not named.
        assert_eq!(amdgpu_ids_name(ids, 0x13c0, 0xc9), None);
        assert_eq!(amdgpu_ids_name(ids, 0x1234, 0xc1), None);
        // A name may hold commas.
        assert_eq!(amdgpu_ids_name("7340,\tC1,\tAMD Radeon Pro, mobile\n", 0x7340, 0xc1).as_deref(), Some("AMD Radeon Pro, mobile"));
    }

    #[test]
    fn the_pci_id_list_names_a_device_within_its_vendor() {
        let ids = "# pci.ids\n10de  NVIDIA Corporation\n\t13c0  GM204 [GeForce GTX 980]\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t13c0  Granite Ridge [Radeon 610M]\n\t\t1043 8877  A board of it\n# A comment inside\n\t164e  Raphael\n1022  Advanced Micro Devices, Inc. [AMD]\n\t1681  Not the GPU\nC 03  Display controller\n\t00  VGA compatible controller\n";
        assert_eq!(pci_ids_name(ids, 0x1002, 0x13c0).as_deref(), Some("Granite Ridge [Radeon 610M]"));
        assert_eq!(pci_ids_name(ids, 0x10de, 0x13c0).as_deref(), Some("GM204 [GeForce GTX 980]"), "the same device id under another vendor");
        assert_eq!(pci_ids_name(ids, 0x1002, 0x164e).as_deref(), Some("Raphael"), "past a board's line and a comment");
        // A device of the next vendor, a board's line and the classes at the end are not the vendor's devices.
        assert_eq!(pci_ids_name(ids, 0x1002, 0x1681), None);
        assert_eq!(pci_ids_name(ids, 0x1002, 0x8877), None);
        assert_eq!(pci_ids_name(ids, 0x1022, 0x0000), None);
        assert_eq!(pci_ids_name(ids, 0x8086, 0x13c0), None, "a vendor not in the list");
    }

    #[test]
    fn nvidia_smi_rows() {
        let gpus = nvidia_gpus("00000000:01:00.0, NVIDIA GeForce RTX 3060 Ti, 8192, 1536\n00000000:02:00.0, Tesla, [N/A], [N/A]\nbad line\n");
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0], ("0000:01:00.0".into(), "NVIDIA GeForce RTX 3060 Ti".into(), Some(8192 << 20), Some(1536 << 20)));
        assert_eq!((gpus[1].2, gpus[1].3), (None, None));
        let apps = nvidia_processes("00000000:01:00.0, 4242, 900\n00000000:01:00.0, 4243, [N/A]\n");
        assert_eq!(apps, vec![("0000:01:00.0".into(), 4242, 900 << 20)]);
    }
}
