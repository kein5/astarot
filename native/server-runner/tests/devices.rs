//! Which GPU "auto" and "gpu" mean for every server of the app, for any vendor, and the names a
//! setting may give a device.

use astarot_server_runner::devices::{is_named_gpu, not_a_compute_gpu, preferred_gpu};
use serde_json::{json, Value};

fn row(name: &str, description: &str, kind: &str, gigabytes: u64) -> Value {
    json!({"name": name, "description": description, "kind": kind, "memory_total": gigabytes << 30, "memory_free": gigabytes << 30})
}

fn cpu() -> Value {
    row("CPU", "12th Gen Intel(R) Core(TM) i7-1255U", "cpu", 32)
}

#[test]
fn a_separate_gpu_comes_first_for_every_vendor() {
    let cases = [
        // speech.cpp lists the integrated GPU first; a separate one is chosen whatever its vendor.
        (
            vec![
                row("Vulkan0", "Intel(R) Iris(R) Xe Graphics", "igpu", 16),
                row("Vulkan1", "NVIDIA GeForce RTX 3060 Ti", "gpu", 8),
                cpu(),
            ],
            Some("Vulkan1"),
        ),
        (
            vec![
                row("Vulkan0", "AMD Radeon(TM) Graphics", "igpu", 2),
                row("Vulkan1", "AMD Radeon RX 7800 XT", "gpu", 16),
                cpu(),
            ],
            Some("Vulkan1"),
        ),
        (
            vec![
                row("Vulkan0", "Intel(R) UHD Graphics 770", "igpu", 8),
                row("Vulkan1", "Intel(R) Arc(TM) B580 Graphics", "gpu", 12),
                cpu(),
            ],
            Some("Vulkan1"),
        ),
        // Two separate GPUs: the one with more memory. Equal ones: the first listed.
        (
            vec![row("Vulkan0", "AMD Radeon RX 6600", "gpu", 8), row("Vulkan1", "NVIDIA GeForce RTX 4090", "gpu", 24)],
            Some("Vulkan1"),
        ),
        (
            vec![row("Vulkan0", "AMD Radeon RX 6600", "gpu", 8), row("Vulkan1", "AMD Radeon RX 6600", "gpu", 8)],
            Some("Vulkan0"),
        ),
        // Only an integrated GPU (a laptop with Intel or AMD graphics only): never chosen.
        (vec![row("Vulkan0", "AMD Radeon(TM) 780M", "igpu", 8), cpu()], None),
        // An integrated GPU with more memory than the separate one still loses.
        (
            vec![
                row("Vulkan0", "Intel(R) Iris(R) Xe Graphics", "igpu", 32),
                row("Vulkan1", "NVIDIA GeForce RTX 3050", "gpu", 4),
            ],
            Some("Vulkan1"),
        ),
        // The Direct3D 12 mapping layer and software rasterizers are not GPUs to compute on.
        (vec![row("Vulkan0", "Microsoft Direct3D12 (Intel(R) Iris(R) Xe Graphics)", "igpu", 8), cpu()], None),
        (vec![row("Vulkan0", "llvmpipe (LLVM 19.1.7, 256 bits)", "igpu", 8), cpu()], None),
        (vec![cpu()], None),
        (vec![], None),
    ];
    for (devices, chosen) in cases {
        assert_eq!(preferred_gpu(&devices).as_deref(), chosen, "{devices:?}");
    }
}

#[test]
fn rows_that_are_not_devices_are_ignored() {
    let rows = [
        Value::Null,
        json!("Vulkan0"),
        json!({"name": "Vulkan0; rm", "kind": "gpu"}),
        json!({"name": "Vulkan2", "description": "AMD Radeon RX 7600", "kind": "gpu", "memory_total": null}),
    ];
    assert_eq!(preferred_gpu(&rows).as_deref(), Some("Vulkan2"));
}

#[test]
fn only_vulkan_and_one_or_two_digits_name_a_gpu() {
    for device in ["Vulkan0", "Vulkan1", "Vulkan42", "Vulkan99"] {
        assert!(is_named_gpu(device), "{device}");
    }
    for device in [
        "Vulkan",
        "Vulkan123",
        "Vulkan1a",
        "VulkanAB",
        "vulkan1",
        "CUDA0",
        "auto",
        "gpu",
        "Vulkan1 --port",
        "Vulkan1\n",
        "",
    ] {
        assert!(!is_named_gpu(device), "{device:?}");
    }
}

#[test]
fn a_separate_gpu_that_cannot_compute_is_never_chosen() {
    // Microsoft's mapping of Vulkan onto Direct3D 12 and the software rasterizers list as
    // separate GPUs too; the other separate GPU is chosen even with less memory.
    for description in [
        "Microsoft Direct3D12 (NVIDIA GeForce RTX 3060 Ti)",
        "Microsoft Direct3D 12 (AMD Radeon RX 7800 XT)",
        "llvmpipe (LLVM 19.1.7, 256 bits)",
        "lavapipe",
        "SwiftShader Device (Subzero)",
        "Microsoft Basic Render Driver",
    ] {
        assert!(not_a_compute_gpu(description), "{description}");
        let rows = [row("Vulkan0", description, "gpu", 24), row("Vulkan1", "AMD Radeon RX 6600", "gpu", 8)];
        assert_eq!(preferred_gpu(&rows).as_deref(), Some("Vulkan1"), "{description}");
        assert_eq!(preferred_gpu(&rows[..1]), None, "{description}");
    }
    assert!(!not_a_compute_gpu("NVIDIA GeForce RTX 3060 Ti"));
}
