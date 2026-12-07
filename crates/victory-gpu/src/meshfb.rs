//! The buffer a mesh program translated as a compute program stores its
//! vertices and primitives in, on a host without mesh shaders
//! (`victory_shader::emit::MeshLayout`), for the replay vertex stage to
//! draw (`State::dispatch_mesh`).
//!
//! One buffer for the process. Each mesh dispatch uses it from its start:
//! barriers around the pair (compute, then draw) order the uses within a
//! list, and lists on the queue run one after another. When a dispatch
//! needs more, a larger buffer replaces it; lists recorded with the old one
//! keep it alive until they are reset (`HostList::keep`).
//!
//! shortcut: a whole dispatch at once, and one pair at a time on the GPU
//! (each compute pass waits for the draw before it). A ring with culled,
//! compacted triangles would let them overlap.

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// The buffer and its size in bytes.
static BUFFER: Mutex<Option<(ID3D12Resource, u64)>> = Mutex::new(None);

/// Most bytes one dispatch may need (`VICTORY_MESH_BUFFER_MB`, default
/// 768): a larger one is dropped.
fn limit() -> u64 {
    static LIMIT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("VICTORY_MESH_BUFFER_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&mb| mb > 0)
            .unwrap_or(768)
            << 20
    })
}

/// A buffer of at least `bytes`, made or grown if needed (to the next
/// power of two from 32 MiB).
pub(crate) fn records(bytes: u64) -> Option<ID3D12Resource> {
    if bytes > limit() {
        return None;
    }
    let mut slot = BUFFER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((buffer, size)) = slot.as_ref()
        && *size >= bytes
    {
        return Some(buffer.clone());
    }
    let size = bytes.next_power_of_two().max(32 << 20).min(limit().next_power_of_two());
    let size = size.max(bytes);
    let buffer = crate::host::host()?.uav_buffer(size)?;
    tracing::info!(mb = size >> 20, "mesh fallback records buffer");
    *slot = Some((buffer.clone(), size));
    Some(buffer)
}
