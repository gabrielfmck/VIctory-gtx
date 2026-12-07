//! The vertex program that draws what a mesh program translated as a
//! compute program stored (a host without mesh shaders, [`super::MeshLayout`]).
//!
//! The draw is a non-indexed triangle list of `max_primitives × 3` vertices
//! an instance, one instance a thread group (so an indirect dispatch's group
//! count is the instance count). Vertex `n` of instance `g` is corner
//! `n % 3` of primitive `n / 3` of group `g`. It reads
//! that primitive's vertex index from the record of its thread group, then
//! that vertex's outputs, and writes them as the pixel program reads them:
//! its outputs are the pixel program's inputs, register for register,
//! matched to the mesh outputs by semantic name and index. Per-primitive
//! outputs are the same at all three corners. A culled primitive has three
//! equal indices and no area.
//!
//! Since no vertex is shared between two triangles, the barycentrics a
//! pixel program reads on a host without `SV_Barycentrics`
//! ([`super::BARY_INPUT`]) are this program's output: (1, 0, 0), (0, 1, 0)
//! or (0, 0, 1) by corner, interpolated by the rasteriser in the mode the
//! pixel program declares.

use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::{SLOT_MESH_OUT, Shader};
use super::{BARY_INPUT, MeshElement, MeshLayout};
use crate::ShaderError;
use crate::dxbc::{Container, FourCC};

/// Semantic kinds a vertex program may write that a pixel program reads:
/// arbitrary, position, render-target and viewport index, clip and cull
/// distances. The others (front face, sample index, primitive id,
/// coverage, barycentrics...) come from the rasteriser.
fn written_by_vertex_stage(kind: u8) -> bool {
    matches!(kind, 0 | 3 | 4 | 5 | 6 | 7)
}

/// The vertex program (a DXIL container) for the mesh program of `layout`
/// and the translated pixel program `ps` (its [`super::HostShader::dxil`]),
/// if the pipeline has one. It reads the records as `t<SLOT_MESH_OUT>` in
/// [`super::ROOT_CBV_SPACE`].
pub fn mesh_replay_vs(layout: &MeshLayout, ps: Option<&[u8]>) -> Result<Vec<u8>, ShaderError> {
    let inputs = match ps {
        Some(ps) => {
            let c = Container::parse(ps)?;
            match c.part(FourCC::ISG1) {
                Some(part) => super::signature(part.data)?,
                None => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    build(layout, &inputs)
}

/// What an output is made of.
enum Source<'l> {
    /// Columns of a mesh output, from column `from` of it.
    Mesh(&'l MeshElement, u8),
    /// The corner's barycentrics.
    Barycentrics,
    /// Zero (the mesh program has no such output).
    Zero,
}

fn build(layout: &MeshLayout, ps_inputs: &[SigElement]) -> Result<Vec<u8>, ShaderError> {
    let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
    if layout.max_primitives == 0 {
        return Err(unsupported("a mesh program without primitives"));
    }
    // The pixel program's inputs this stage writes, register for register.
    let mut outputs: Vec<SigElement> = ps_inputs
        .iter()
        .filter(|e| written_by_vertex_stage(e.kind) && e.row.is_some())
        .cloned()
        .collect();
    // What the rasteriser reads that a pixel program need not declare:
    // clip and cull distances, the render-target and viewport index. Each
    // in a row of its own after the others.
    for m in &layout.elements {
        if !matches!(m.kind, 4..=7) || outputs.iter().any(|o| o.kind == m.kind && o.index == m.index) {
            continue;
        }
        let row = outputs.iter().filter_map(|e| e.row).map(|r| r + 1).max().unwrap_or(1);
        outputs.push(SigElement {
            name: m.name.clone(),
            index: m.index,
            kind: m.kind,
            comp: m.comp,
            interp: if m.kind >= 6 { 2 } else { 1 },
            row: Some(row),
            col: 0,
            cols: m.cols,
            usage: 0,
            half: false,
        });
    }
    if !outputs.iter().any(|e| e.kind == 3) {
        let row = outputs.iter().filter_map(|e| e.row).map(|r| r + 1).max().unwrap_or(0);
        outputs.push(SigElement {
            name: "SV_Position".into(),
            index: 0,
            kind: 3,
            comp: 9,
            interp: 4,
            row: Some(row),
            col: 0,
            cols: 4,
            usage: 0,
            half: false,
        });
    }
    for e in &mut outputs {
        e.usage = (1 << e.cols) - 1;
        e.half = false;
        if e.kind == 3 {
            e.interp = 4;
        }
    }
    let sources: Vec<Source> = outputs
        .iter()
        .map(|o| {
            if o.kind == 0 && o.name.eq_ignore_ascii_case(BARY_INPUT) {
                return Source::Barycentrics;
            }
            let found = layout.elements.iter().find(|m| {
                if o.kind == 3 {
                    m.kind == 3 && !m.per_primitive
                } else {
                    m.name.eq_ignore_ascii_case(&o.name) && m.index == o.index
                }
            });
            match found {
                // The pixel program may read the element from a later
                // column than the mesh program packed it at (a float2
                // read from .zw of a float4 it declares on its own).
                Some(m) => Source::Mesh(m, 0),
                None => Source::Zero,
            }
        })
        .collect();

    let mut s = Shader::new(false);
    let id_input = |name: &str, kind: u8, row: u32| SigElement {
        name: name.into(),
        index: 0,
        kind,
        comp: 5,
        interp: 0,
        row: Some(row),
        col: 0,
        cols: 1,
        usage: 1,
        half: false,
    };
    s.inputs = vec![id_input("SV_VertexID", 1, 0), id_input("SV_InstanceID", 2, 1)];
    let b = s.entry;
    let i32t = s.t.i32;
    let k = |s: &mut Shader, v: u32| s.m.i32(v);

    let args = [k(&mut s, 0), k(&mut s, 0), s.m.i8(0), s.m.undef(i32t)];
    let vertex = s.op(b, "loadInput.i32", Attr::ReadNone, i32t, 4, &args);
    let args = [k(&mut s, 1), k(&mut s, 0), s.m.i8(0), s.m.undef(i32t)];
    let group = s.op(b, "loadInput.i32", Attr::ReadNone, i32t, 4, &args);
    let three = k(&mut s, 3);
    let p = s.m.bin(b, Bin::UDiv, vertex, three);
    let corner = s.m.bin(b, Bin::URem, vertex, three);
    // (Past the group's primitives: none of a draw of max_primitives × 3.)
    let maxp = k(&mut s, layout.max_primitives);
    let p = s.m.bin(b, Bin::URem, p, maxp);
    let gd = k(&mut s, layout.group_dwords());
    let base = s.m.bin(b, Bin::Mul, group, gd);

    // The corner's vertex index.
    let at = s.m.bin(b, Bin::Mul, p, three);
    let at = s.m.bin(b, Bin::Add, at, corner);
    let at = s.m.bin(b, Bin::Add, base, at);
    let v = load(&mut s, at, 1)[0];
    let v = s.m.cast(b, Cast::Bitcast, v, i32t);
    // Past the vertices any lane writes: vertex 0 (the program culls such
    // primitives, `emit_indices`, so this only keeps reads in the record).
    let maxv = k(&mut s, layout.max_vertices.max(1));
    let inside = s.m.cmp(b, pred::IULT, v, maxv);
    let zero = k(&mut s, 0);
    let v = s.m.select(b, inside, v, zero);

    // Where the vertex's and the primitive's outputs begin.
    let record = |s: &mut Shader, start: u32, index: V, dwords: u32| {
        let n = s.m.i32(dwords);
        let first = s.m.bin(b, Bin::Mul, index, n);
        let start = s.m.i32(start);
        let first = s.m.bin(b, Bin::Add, first, start);
        s.m.bin(b, Bin::Add, base, first)
    };
    let vertex_at = record(&mut s, layout.vertices_at(), v, layout.vertex_dwords);
    let prim_at = record(&mut s, layout.prims_at(), p, layout.prim_dwords);

    // Barycentrics: corner c weighs 1.
    let (one, nought) = (s.m.f32(1.0f32.to_bits()), s.m.f32(0));
    let weights: Vec<V> = (0..3)
        .map(|c| {
            let kc = s.m.i32(c);
            let here = s.m.cmp(b, pred::EQ, corner, kc);
            s.m.select(b, here, one, nought)
        })
        .collect();

    for (id, (o, source)) in outputs.iter().zip(&sources).enumerate() {
        let float = o.comp == 9;
        let values: Vec<V> = match source {
            Source::Barycentrics => (0..o.cols).map(|c| weights.get(usize::from(c)).copied().unwrap_or(nought)).collect(),
            Source::Zero => vec![nought; usize::from(o.cols)],
            Source::Mesh(m, from) => {
                let start = if m.per_primitive { prim_at } else { vertex_at };
                let first = s.m.i32(m.offset + u32::from(*from));
                let at = s.m.bin(b, Bin::Add, start, first);
                let n = o.cols.min(m.cols.saturating_sub(*from)).max(1);
                let mut got = load(&mut s, at, n);
                got.resize(usize::from(o.cols), nought);
                got
            }
        };
        let name = if float { "storeOutput.f32" } else { "storeOutput.i32" };
        for (col, &x) in values.iter().enumerate() {
            let x = if float { x } else { s.m.cast(b, Cast::Bitcast, x, i32t) };
            let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col as u8), x];
            s.op(b, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
    }
    s.outputs = outputs;
    s.m.terminate(b, Term::Ret);
    Ok(s.finish())
}

/// `n` (1 to 4) dwords from dword `at` of the records, as floats.
fn load(s: &mut Shader, at: V, n: u8) -> Vec<V> {
    let b = s.entry;
    let h = s.root_srv_handle(SLOT_MESH_OUT);
    let two = s.m.i32(2);
    let byte = s.m.bin(b, Bin::Shl, at, two);
    let iu = s.m.undef(s.t.i32);
    let mask = s.m.i8((1u8 << n) - 1);
    let align = s.m.i32(4);
    let r = s.op(b, "rawBufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 139, &[h, byte, iu, mask, align]);
    (0..u32::from(n)).map(|c| s.m.extract(b, r, c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(name: &str, index: u32, kind: u8, comp: u8, row: u32, cols: u8, interp: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index,
            kind,
            comp,
            interp,
            row: Some(row),
            col: 0,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        }
    }

    fn layout() -> MeshLayout {
        MeshLayout {
            threads: 64,
            max_vertices: 64,
            max_primitives: 64,
            vertex_dwords: 8,
            prim_dwords: 1,
            elements: vec![
                MeshElement { name: "SV_Position".into(), index: 0, kind: 3, comp: 9, cols: 4, per_primitive: false, offset: 0 },
                MeshElement { name: "TEXCOORD".into(), index: 0, kind: 0, comp: 9, cols: 4, per_primitive: false, offset: 4 },
                MeshElement { name: "TEXCOORD".into(), index: 1, kind: 0, comp: 5, cols: 1, per_primitive: true, offset: 0 },
            ],
        }
    }

    /// A vertex program whose outputs are the pixel program's inputs, with
    /// the barycentrics and a per-primitive integer; the validator, where
    /// there is one, accepts it.
    #[test]
    fn the_replay_stage_writes_what_the_pixel_stage_reads() {
        let ps = [
            element("SV_Position", 0, 3, 9, 0, 4, 4),
            element("TEXCOORD", 0, 0, 9, 1, 4, 2),
            element("TEXCOORD", 1, 0, 5, 2, 1, 1),
            element(BARY_INPUT, 0, 0, 9, 3, 3, 2),
            SigElement { row: None, ..element("SV_IsFrontFace", 0, 13, 1, 0, 1, 1) },
        ];
        let vs = build(&layout(), &ps).unwrap();
        let c = Container::parse(&vs).unwrap();
        // Program version: vertex (1), shader model 6.6.
        assert_eq!(c.part(FourCC::DXIL).unwrap().data[..4], [0x66, 0, 1, 0]);
        let outs = super::super::signature(c.part(FourCC::OSG1).unwrap().data).unwrap();
        assert_eq!(outs.len(), 4);
        for (o, i) in outs.iter().zip(&ps) {
            assert_eq!((&o.name, o.index, o.row, o.cols), (&i.name, i.index, i.row, i.cols));
        }
        #[cfg(windows)]
        if let Ok(mut v) = super::super::validator::Validator::load(
            super::super::validator::Validator::default_path().as_deref(),
        ) {
            v.validate(&mut vs.clone()).unwrap();
            let alone = build(&layout(), &[]).unwrap();
            v.validate(&mut alone.clone()).unwrap();
        }
    }
}
