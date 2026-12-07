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

/// Bytes the records of one indirect mesh dispatch may take: its group
/// count is only known on the GPU, so it is cut to what fits
/// ([`convert`]'s `cap`).
pub(crate) fn indirect_bytes() -> u64 {
    limit().min(256 << 20)
}

/// The arguments of one indirect mesh dispatch made into the fallback's
/// two: a dispatch of its groups (`[x, 1, 1]` at byte 0) and a draw of
/// `verts` vertices an instance, one instance a group (at byte 16).
const CONVERT: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), SRV(t0), SRV(t1), UAV(u0)"
cbuffer C : register(b0) { uint record; uint has_count; uint cap; uint verts; };
ByteAddressBuffer args : register(t0);
ByteAddressBuffer count : register(t1);
RWByteAddressBuffer outp : register(u0);
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void main() {
    uint x = args.Load(0);
    // A slot the title has not filled holds all ones (see the argument clamp).
    if (x > 65535u) { x = 0; }
    if (has_count != 0 && count.Load(0) <= record) { x = 0; }
    x = min(x, cap);
    outp.Store4(0, uint4(x, 1u, 1u, 0u));
    outp.Store4(16, uint4(verts, x, 0u, 0u));
}
"#;

struct Convert {
    root: windows::Win32::Graphics::Direct3D12::ID3D12RootSignature,
    pso: windows::Win32::Graphics::Direct3D12::ID3D12PipelineState,
    out: ID3D12Resource,
}

fn converter() -> Option<&'static Convert> {
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::s;
    static MADE: std::sync::OnceLock<Option<Convert>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let host = crate::host::host()?;
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: the source and names live through the calls; out pointers
        // ours; the blob's own bytes.
        let made = unsafe {
            D3DCompile(
                CONVERT.as_ptr().cast(),
                CONVERT.len(),
                s!("meshfb"),
                None,
                None,
                s!("main"),
                s!("cs_5_1"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            )
            .and_then(|()| {
                let code = code.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes)?;
                let pso = host.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: bytes.as_ptr().cast(),
                        BytecodeLength: bytes.len(),
                    },
                    ..Default::default()
                })?;
                Ok((root, pso))
            })
        };
        match made {
            Ok((root, pso)) => Some(Convert { root, pso, out: host.uav_buffer(64 << 10)? }),
            Err(e) => {
                tracing::warn!(error = %e, "no mesh fallback argument pass: indirect mesh dispatches dropped");
                None
            }
        }
    })
    .as_ref()
}

/// Records the making of the fallback's arguments for record `record` of an
/// indirect mesh dispatch whose arguments are at `args` (GPU address) and
/// whose count, if any, is at `count`. Returns the buffer that holds them,
/// in the indirect-argument state (the caller moves it back to the common
/// state when done with it). Replaces the list's compute root signature and
/// pipeline.
pub(crate) fn convert(
    l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    args: u64,
    count: Option<u64>,
    record: u32,
    cap: u32,
    verts: u32,
) -> Option<ID3D12Resource> {
    use windows::Win32::Graphics::Direct3D12::*;
    let c = converter()?;
    if !args.is_multiple_of(4) || count.is_some_and(|c| !c.is_multiple_of(4)) {
        return None;
    }
    let constants = [record, u32::from(count.is_some()), cap, verts];
    // SAFETY: an open list; our root signature, pipeline and buffer; live
    // argument and count buffers, read where they are (buffers are promoted
    // to a read state implicitly).
    unsafe {
        let out = c.out.GetGPUVirtualAddress();
        // Earlier shader writes of the arguments and count first.
        l.ResourceBarrier(&[
            D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() },
            crate::host::transition(&c.out, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ]);
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        l.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, args);
        l.SetComputeRootShaderResourceView(2, count.unwrap_or(args));
        l.SetComputeRootUnorderedAccessView(3, out);
        l.Dispatch(1, 1, 1);
        l.ResourceBarrier(&[crate::host::transition(
            &c.out,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
        )]);
    }
    Some(c.out.clone())
}
