//! The device rules every server follows, so that the speech.cpp servers and llama.cpp's server
//! take the same GPU: the names a setting may give, the devices that cannot compute, and the GPU
//! "auto" and "gpu" mean in the rows `speech devices --json` prints.

use serde_json::Value;

/// One of the names `speech devices` prints for a Vulkan device (Vulkan0..Vulkan99).
pub fn is_named_gpu(device: &str) -> bool {
    device
        .strip_prefix("Vulkan")
        .is_some_and(|digits| (1..=2).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Vulkan devices that are not a GPU of this PC to compute on: a software rasterizer, and
/// Microsoft's mapping of Vulkan onto Direct3D 12, on which models load and the first
/// compute fails.
pub fn not_a_compute_gpu(description: &str) -> bool {
    let text = description.to_ascii_lowercase();
    ["llvmpipe", "lavapipe", "swiftshader", "direct3d 12", "direct3d12", "microsoft basic"]
        .iter()
        .any(|name| text.contains(name))
}

/// The kind of a `speech devices --json` row that is a GPU, `gpu` or `igpu`; None for the CPU
/// and for anything else.
pub fn kind(row: &Value) -> Option<&str> {
    row.get("kind")?.as_str().filter(|kind| matches!(*kind, "gpu" | "igpu"))
}

/// Whether a GPU is one the servers may be started on: a separate GPU. The settings offer
/// only the CPU and separate GPUs; an integrated GPU shares the PC's memory with everything
/// else and is not a choice, not even for "auto" and "gpu".
pub fn selectable(kind: &str) -> bool {
    kind == "gpu"
}

/// The Vulkan device "auto" and "gpu" mean, from `speech devices --json` rows, or None.
///
/// speech.cpp takes the first GPU it lists, and lists an integrated GPU first on a PC with
/// both. Only a separate GPU is chosen ([`selectable`]), the one with the most memory. AMD,
/// Intel and NVIDIA are treated alike.
pub fn preferred_gpu(rows: &[Value]) -> Option<String> {
    let mut best: Option<(u64, &str)> = None;
    for row in rows {
        let (Some(kind), Some(name)) = (kind(row), row.get("name").and_then(Value::as_str)) else { continue };
        let description = match row.get("description") {
            None => String::new(),
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
        };
        if !selectable(kind) || !is_named_gpu(name) || not_a_compute_gpu(&description) {
            continue;
        }
        let rank = row.get("memory_total").and_then(Value::as_u64).unwrap_or(0);
        // The first of equals, as speech.cpp lists them.
        if best.is_none_or(|(held, _)| rank > held) {
            best = Some((rank, name));
        }
    }
    best.map(|(_, name)| name.to_owned())
}
