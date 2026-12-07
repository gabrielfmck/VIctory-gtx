//! What the host GPU offers of the features translated shaders lean on
//! (`victory caps`): which paths a card without them would need instead.
//! Pre-Turing NVIDIA cards (GTX 10xx) lack mesh shaders and, depending on
//! the driver, barycentrics; the title draws most of its world with mesh
//! programs, so on such a card it shows the sky and particles alone.

use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;

/// One line per feature: its name, what the host has and whether the
/// translator's output needs more.
pub fn report() -> Vec<(&'static str, String, bool)> {
    let Some(host) = crate::host::host() else {
        return vec![("device", "no D3D12 device".into(), false)];
    };
    let device = &host.device;
    let mut lines = Vec::new();
    lines.push(("adapter", adapter_name(device), true));

    // The highest shader model: ask from the top down (a runtime that does
    // not know the one asked for refuses the query).
    let mut sm = None;
    for want in [D3D_SHADER_MODEL_6_8, D3D_SHADER_MODEL_6_7, D3D_SHADER_MODEL_6_6, D3D_SHADER_MODEL_6_5, D3D_SHADER_MODEL_6_0] {
        let mut m = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: want };
        if query(device, D3D12_FEATURE_SHADER_MODEL, &mut m) {
            sm = Some(m.HighestShaderModel.0);
            break;
        }
    }
    let sm_text = sm.map_or("unknown".into(), |m| format!("{}.{}", m >> 4, m & 0xF));
    lines.push(("shader model", sm_text, sm.is_some_and(|m| m >= D3D_SHADER_MODEL_6_6.0)));

    let mut o7 = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    let mesh = query(device, D3D12_FEATURE_D3D12_OPTIONS7, &mut o7)
        && o7.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED;
    lines.push(("mesh shaders", format!("tier {}", o7.MeshShaderTier.0), mesh));

    let mut o3 = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
    let bary = query(device, D3D12_FEATURE_D3D12_OPTIONS3, &mut o3) && o3.BarycentricsSupported.as_bool();
    lines.push(("barycentrics", yes(bary), bary));

    let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    let waves = query(device, D3D12_FEATURE_D3D12_OPTIONS1, &mut o1);
    lines.push((
        "wave lanes",
        format!("{}-{}", o1.WaveLaneCountMin, o1.WaveLaneCountMax),
        waves && o1.WaveOps.as_bool(),
    ));

    let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let base = query(device, D3D12_FEATURE_D3D12_OPTIONS, &mut o);
    lines.push((
        "resource binding",
        format!("tier {}", o.ResourceBindingTier.0),
        base && o.ResourceBindingTier.0 >= D3D12_RESOURCE_BINDING_TIER_3.0,
    ));
    lines.push(("typed UAV loads", yes(o.TypedUAVLoadAdditionalFormats.as_bool()), o.TypedUAVLoadAdditionalFormats.as_bool()));
    lines.push(("ROVs", yes(o.ROVsSupported.as_bool()), true));

    let mut o9 = D3D12_FEATURE_DATA_D3D12_OPTIONS9::default();
    let a64 = query(device, D3D12_FEATURE_D3D12_OPTIONS9, &mut o9) && o9.AtomicInt64OnTypedResourceSupported.as_bool();
    lines.push(("64-bit typed atomics", yes(a64), true));

    let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    let rt = query(device, D3D12_FEATURE_D3D12_OPTIONS5, &mut o5) && o5.RaytracingTier != D3D12_RAYTRACING_TIER_NOT_SUPPORTED;
    lines.push(("ray tracing", format!("tier {}", o5.RaytracingTier.0), true));
    let _ = rt;

    let mut o6 = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    let vrs = query(device, D3D12_FEATURE_D3D12_OPTIONS6, &mut o6);
    lines.push(("variable rate shading", format!("tier {}", if vrs { o6.VariableShadingRateTier.0 } else { 0 }), true));

    lines
}

fn yes(b: bool) -> String {
    if b { "yes".into() } else { "no".into() }
}

fn query<T>(device: &ID3D12Device, feature: D3D12_FEATURE, data: &mut T) -> bool {
    // SAFETY: the query writes the structure of the given size.
    unsafe {
        device
            .CheckFeatureSupport(feature, (data as *mut T).cast(), size_of::<T>() as u32)
            .is_ok()
    }
}

fn adapter_name(device: &ID3D12Device) -> String {
    // SAFETY: plain DXGI queries.
    unsafe {
        let luid = device.GetAdapterLuid();
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory4>() else {
            return "unknown".into();
        };
        let Ok(adapter) = factory.EnumAdapterByLuid::<IDXGIAdapter1>(luid) else {
            return "unknown".into();
        };
        let Ok(desc) = adapter.GetDesc1() else {
            return "unknown".into();
        };
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        format!(
            "{} ({} MB)",
            String::from_utf16_lossy(&desc.Description[..end]),
            desc.DedicatedVideoMemory / (1 << 20)
        )
    }
}
