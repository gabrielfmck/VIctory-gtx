//! Which processors our own threads run on, where a processor has two kinds
//! of cores. `cpu_sets` and `keep_on_fast_cores` are fxceless/victory-fork's
//! (`framelog.rs`, commit 0b0074e0, GPL-3.0-or-later, as this).

/// One processor set of group 0: its id, its efficiency class (higher is
/// faster) and the last-level cache it shares with others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Set {
    id: u32,
    class: u8,
    cache: u8,
}

/// The system's processor sets of group 0.
fn cpu_sets() -> Vec<Set> {
    use windows_sys::Win32::System::SystemInformation::{GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut bytes = 0u32;
    // SAFETY: a size query, then the call into a buffer of that size.
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut bytes, GetCurrentProcess(), 0) };
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8).max(1)];
    // SAFETY: as above; the buffer holds `bytes` bytes, aligned for the records.
    let ok = unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr().cast(), bytes, &mut bytes, GetCurrentProcess(), 0) };
    let mut sets = Vec::new();
    let mut at = 0usize;
    while ok != 0 && at + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= bytes as usize {
        // SAFETY: a record inside the buffer; each says its own size.
        let info = unsafe { &*(buffer.as_ptr().cast::<u8>().add(at).cast::<SYSTEM_CPU_SET_INFORMATION>()) };
        if info.Size == 0 {
            break;
        }
        // SAFETY: the record's type is CpuSet (the only one there is).
        let set = unsafe { &info.Anonymous.CpuSet };
        if set.Group == 0 {
            sets.push(Set {
                id: set.Id,
                class: set.EfficiencyClass,
                cache: set.LastLevelCacheIndex,
            });
        }
        at += info.Size as usize;
    }
    sets
}

/// The sets of the fastest class, if there are slower ones too.
fn fast_of(sets: &[Set]) -> Vec<u32> {
    let best = sets.iter().map(|c| c.class).max().unwrap_or(0);
    let fast: Vec<u32> = sets.iter().filter(|c| c.class == best).map(|c| c.id).collect();
    if fast.len() == sets.len() { Vec::new() } else { fast }
}

/// The sets sharing the first last-level cache, if there is more than one
/// (Ryzen 3000 and older: two or more CCXs of three or four cores, with a
/// slow path between their caches; also chips with two dies).
fn one_cache_of(sets: &[Set]) -> Vec<u32> {
    let Some(first) = sets.iter().map(|c| c.cache).min() else {
        return Vec::new();
    };
    let one: Vec<u32> = sets.iter().filter(|c| c.cache == first).map(|c| c.id).collect();
    if one.len() == sets.len() { Vec::new() } else { one }
}

/// Whether, on a processor whose cores are all of one kind, the threads
/// [`keep_on_fast_cores`] asks for are kept on one last-level cache instead
/// (`VICTORY_SAME_CACHE=1`; off by default). The submitting thread and its
/// helpers hand each other the same data; across two CCXs that data goes
/// through memory. Only the threads of stages 1 and 2 are asked for
/// (`VICTORY_FAST_CORES`): one CCX of a Ryzen 5 3600 runs six at a time.
fn same_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SAME_CACHE").is_some_and(|v| v == "1"))
}

/// What [`ask`] selects: the fast cores where there are two kinds, else
/// (if asked for) one cache's cores; with what it is and of how many.
fn selection(sets: &[Set], same_cache: bool) -> (Vec<u32>, &'static str) {
    let fast = fast_of(sets);
    if !fast.is_empty() {
        return (fast, "the fast cores");
    }
    if same_cache {
        return (one_cache_of(sets), "one last-level cache");
    }
    (Vec::new(), "")
}

/// `VICTORY_FAST_CORES`: 0: no thread asks; 1: the threads a frame waits for
/// one by one; 2 (the default): the threads they share their work with too;
/// 3: those that work beside the rest as well (lists translated, descriptors
/// made): more threads by then than the fast cores run at a time, while the
/// slow ones stood idle.
fn stage() -> u32 {
    static STAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *STAGE.get_or_init(|| std::env::var("VICTORY_FAST_CORES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(2))
}

/// Asks the system to run the calling thread, which a frame waits for, on
/// the fast cores only, where the processor has two kinds. That fork's submit
/// thread was found on a slow one in 1,529 looks of 24,021. (A selection of
/// processors is a preference the scheduler keeps unless nothing of it is
/// free.) The title's threads are not asked for.
pub(crate) fn keep_on_fast_cores(what: &str) {
    ask(what, 1);
}

/// [`keep_on_fast_cores`] for one of the threads a submission's preparing or
/// a landing shares its work with.
pub(crate) fn keep_helper_on_fast_cores(what: &str) {
    ask(what, 2);
}

/// [`keep_on_fast_cores`] for one of many threads whose work is ahead of what
/// a frame waits for.
pub(crate) fn keep_many_on_fast_cores(what: &str) {
    ask(what, 3);
}

fn ask(what: &str, from: u32) {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};
    if stage() < from {
        return;
    }
    static FAST: std::sync::OnceLock<(Vec<u32>, &'static str, usize)> = std::sync::OnceLock::new();
    let (fast, kind, of) = FAST.get_or_init(|| {
        let sets = cpu_sets();
        let (selected, kind) = selection(&sets, same_cache());
        (selected, kind, sets.len())
    });
    // All alike (or nothing known): nothing to ask for.
    if fast.is_empty() {
        return;
    }
    // One cache holds fewer threads than the many of stage 3 would bring.
    if *kind != "the fast cores" && from > 2 {
        return;
    }
    // SAFETY: our own thread and a list of the system's own set ids.
    let ok = unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), fast.as_ptr(), fast.len() as u32) };
    if ok == 0 {
        tracing::warn!(what, on = *kind, error = %std::io::Error::last_os_error(), "the thread could not be kept where asked");
    } else {
        tracing::info!(what, on = *kind, sets = fast.len(), of, "the thread is kept on a part of the processor (VICTORY_FAST_CORES=0: not)");
    }
}

/// Whether the threads the submitting thread waits for run at its priority
/// (`VICTORY_HELPER_PRIORITY`, on unless `0`; VIctory-NVIDIA 80c70b71, PR #22).
fn helpers_raised() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HELPER_PRIORITY").is_none_or(|v| v != "0"))
}

/// A helper's priority ([`helpers_raised`]).
pub(crate) struct Priority {
    applied: Option<bool>,
}

impl Priority {
    pub(crate) fn new() -> Self {
        let mut priority = Self { applied: None };
        priority.keep();
        priority
    }

    pub(crate) fn keep(&mut self) {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
        };
        let on = helpers_raised();
        if self.applied == Some(on) {
            return;
        }
        let priority = if on { THREAD_PRIORITY_ABOVE_NORMAL } else { THREAD_PRIORITY_NORMAL };
        // SAFETY: our own thread.
        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
        self.applied = Some(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_cores_are_those_of_the_best_class_if_there_is_a_worse_one() {
        let set = |id, class, cache| Set { id, class, cache };
        assert_eq!(fast_of(&[set(256, 1, 0), set(257, 1, 0), set(258, 0, 0)]), [256, 257]);
        assert!(fast_of(&[set(256, 0, 0), set(257, 0, 0)]).is_empty());
        assert!(fast_of(&[]).is_empty());
        assert!(!cpu_sets().is_empty());
        std::thread::spawn(|| keep_on_fast_cores("test")).join().unwrap();
    }

    #[test]
    fn one_cache_is_the_first_ccx_if_there_are_more() {
        let set = |id, cache| Set { id, class: 0, cache };
        // Ryzen 5 3600: two CCXs of three cores, two threads each.
        let r5: Vec<Set> = (0..12).map(|i| set(256 + i, if i < 6 { 0 } else { 6 })).collect();
        assert_eq!(one_cache_of(&r5), [256, 257, 258, 259, 260, 261]);
        assert!(one_cache_of(&[set(256, 0), set(257, 0)]).is_empty());
        assert!(one_cache_of(&[]).is_empty());
        // Fast cores win; one cache only when asked for.
        assert_eq!(selection(&r5, true).0.len(), 6);
        assert!(selection(&r5, false).0.is_empty());
        let hybrid = [Set { id: 256, class: 1, cache: 0 }, Set { id: 257, class: 0, cache: 0 }];
        assert_eq!(selection(&hybrid, true), (vec![256], "the fast cores"));
    }
}
