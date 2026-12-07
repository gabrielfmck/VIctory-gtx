//! Diagnostics: what the card spends its time on, by pipeline
//! (`VICTORY_PASS_TIMES=1`). Every so often, the draws and dispatches of
//! some frames are stood between two timestamps of the card's; a few seconds
//! later the times are summed by pipeline name and the most costly are
//! written to `pass-times.txt` in the working folder (and the log).
//!
//! The times overlap where the card runs work side by side (draws without a
//! barrier between them): a share adds up to more than the frame. They are
//! for ranking, not for adding up.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::*;

/// Timestamps in the heap: two an operation.
const SLOTS: usize = 1 << 16;
/// Between two captures.
const EVERY: Duration = Duration::from_secs(8);
/// After a capture is full, before its times are read (its lists have run).
const SETTLE: Duration = Duration::from_secs(4);

struct Heap {
    heap: ID3D12QueryHeap,
    buffer: ID3D12Resource,
    back: *const u64,
    ticks_per_ms: f64,
}

// SAFETY: free-threaded objects; the mapping is only read.
unsafe impl Send for Heap {}
// SAFETY: as above.
unsafe impl Sync for Heap {}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PASS_TIMES").is_some_and(|v| v == "1"))
}

static NEXT: AtomicUsize = AtomicUsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
/// The name of each operation, by its first slot / 2.
static NAMES: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
/// Frames presented while a capture is open.
static FRAMES: AtomicUsize = AtomicUsize::new(0);

fn heap() -> Option<&'static Heap> {
    static HEAP: OnceLock<Option<Heap>> = OnceLock::new();
    HEAP.get_or_init(|| {
        let host = super::host()?;
        let (buffer, back) = host.shared_buffer((SLOTS * 8) as u64)?;
        // SAFETY: plain creation; a fresh mapping of that size.
        unsafe {
            std::ptr::write_bytes(back, 0, SLOTS * 8);
            let mut heap: Option<ID3D12QueryHeap> = None;
            host.device
                .CreateQueryHeap(
                    &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: SLOTS as u32, NodeMask: 0 },
                    &mut heap,
                )
                .ok()?;
            let frequency = host.queue.GetTimestampFrequency().ok()?;
            *NAMES.lock().unwrap_or_else(|e| e.into_inner()) = vec![None; SLOTS / 2];
            let made = Heap { heap: heap?, buffer, back: back as *const u64, ticks_per_ms: frequency as f64 / 1e3 };
            let _ = std::thread::Builder::new().name("victory-pass-times".into()).spawn(report_loop);
            tracing::warn!("timing every draw and dispatch now and then (VICTORY_PASS_TIMES): pass-times.txt");
            Some(made)
        }
    })
    .as_ref()
}

/// Before an operation on `list`: the place of its stamps, if this one is timed.
pub(crate) fn begin(list: &ID3D12GraphicsCommandList) -> Option<usize> {
    if !on() {
        return None;
    }
    let h = heap()?;
    if !OPEN.load(Ordering::Relaxed) {
        return None;
    }
    let at = NEXT.fetch_add(2, Ordering::Relaxed);
    if at + 2 > SLOTS {
        OPEN.store(false, Ordering::Relaxed);
        return None;
    }
    // SAFETY: an open list; a slot of ours.
    unsafe { list.EndQuery(&h.heap, D3D12_QUERY_TYPE_TIMESTAMP, at as u32) };
    Some(at)
}

/// After it: `name` is what it is counted under.
pub(crate) fn end(list: &ID3D12GraphicsCommandList, at: Option<usize>, name: &str) {
    let (Some(at), Some(h)) = (at, heap()) else { return };
    // SAFETY: an open list; our slots, resolved into our buffer.
    unsafe {
        list.EndQuery(&h.heap, D3D12_QUERY_TYPE_TIMESTAMP, at as u32 + 1);
        list.ResolveQueryData(&h.heap, D3D12_QUERY_TYPE_TIMESTAMP, at as u32, 2, &h.buffer, at as u64 * 8);
    }
    if let Some(slot) = NAMES.lock().unwrap_or_else(|e| e.into_inner()).get_mut(at / 2) {
        *slot = Some(name.to_owned());
    }
}

/// A frame was presented.
pub(crate) fn frame() {
    if on() && OPEN.load(Ordering::Relaxed) {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

fn report_loop() {
    std::thread::sleep(Duration::from_secs(15));
    let mut round = 0;
    loop {
        let Some(h) = heap() else { return };
        // SAFETY: the mapping holds SLOTS tick counts.
        unsafe { std::ptr::write_bytes(h.back as *mut u64, 0, SLOTS) };
        NAMES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().for_each(|n| *n = None);
        FRAMES.store(0, Ordering::Relaxed);
        NEXT.store(0, Ordering::Relaxed);
        OPEN.store(true, Ordering::Relaxed);
        // Until full, or at most ten seconds.
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if !OPEN.load(Ordering::Relaxed) {
                break;
            }
        }
        OPEN.store(false, Ordering::Relaxed);
        std::thread::sleep(SETTLE);
        round += 1;
        report(h, round);
        std::thread::sleep(EVERY);
    }
}

fn report(h: &Heap, round: usize) {
    let used = NEXT.load(Ordering::Relaxed).min(SLOTS);
    let frames = FRAMES.load(Ordering::Relaxed).max(1);
    let names = NAMES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // SAFETY: the mapping holds SLOTS tick counts, written by lists that have run.
    let back = unsafe { std::slice::from_raw_parts(h.back, SLOTS) };
    let mut by: std::collections::HashMap<&str, (f64, usize)> = std::collections::HashMap::new();
    let (mut total, mut timed) = (0.0, 0);
    for at in (0..used).step_by(2) {
        let (Some(name), from, to) = (names[at / 2].as_deref(), back[at], back[at + 1]) else { continue };
        if from == 0 || to < from {
            continue;
        }
        let ms = (to - from) as f64 / h.ticks_per_ms;
        let e = by.entry(name).or_default();
        e.0 += ms;
        e.1 += 1;
        total += ms;
        timed += 1;
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    let mut text = format!(
        "pass times, round {round}: {timed} operations over {frames} frames, {:.1} ms of operations a frame \
         (overlapping work counts twice)\n  ms/frame   share  count/frame  pipeline\n",
        total / frames as f64
    );
    for (name, (ms, count)) in rows.iter().take(40) {
        text += &format!(
            "  {:8.2}  {:5.1}%  {:10.1}  {name}\n",
            ms / frames as f64,
            100.0 * ms / total.max(1e-9),
            *count as f64 / frames as f64
        );
    }
    tracing::warn!("{text}");
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("pass-times.txt")
        .and_then(|mut f| std::io::Write::write_all(&mut f, (text + "\n").as_bytes()));
}
