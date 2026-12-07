//! Frame-rate cap at the host's `Present` (`VICTORY_FPS_CAP`, frames per
//! second; unset or 0: no cap).
//!
//! Frame generation outside the emulator (Lossless Scaling and the like)
//! interpolates between presents and needs them evenly spaced: a cap a
//! little under the rate the emulator reaches turns its uneven frame times
//! into a steady base. Presents are spaced on a fixed grid; a late frame
//! moves the grid instead of being followed by a burst of quick ones.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Below this much left, the wait spins instead of sleeping (a sleep can
/// overshoot by about a timer tick).
const SPIN: Duration = Duration::from_micros(1500);

/// The interval between presents, if a cap is set.
fn interval() -> Option<Duration> {
    static INTERVAL: OnceLock<Option<Duration>> = OnceLock::new();
    *INTERVAL.get_or_init(|| {
        let fps = parse_cap(&std::env::var("VICTORY_FPS_CAP").unwrap_or_default())?;
        tracing::warn!(fps, "frame-rate cap active at the host's Present (VICTORY_FPS_CAP)");
        Some(Duration::from_secs_f64(1.0 / fps))
    })
}

/// A cap from its variable: frames per second, 1 to 240 (fractions allowed).
fn parse_cap(text: &str) -> Option<f64> {
    let fps = text.trim().parse::<f64>().ok()?;
    (fps.is_finite() && fps > 0.0).then(|| fps.clamp(1.0, 240.0))
}

/// Waits until this present is due, if a cap is set. Called just before
/// the host's `Present`.
pub(crate) fn before_present() {
    let Some(interval) = interval() else {
        return;
    };
    static DUE: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut slot) = DUE.lock() else {
        return;
    };
    let now = Instant::now();
    let due = match *slot {
        Some(due) if due > now => due,
        // Late (or the first frame): present now and start the grid here.
        _ => now,
    };
    wait_until(due);
    *slot = Some(due + interval);
}

fn wait_until(due: Instant) {
    loop {
        let now = Instant::now();
        if now >= due {
            return;
        }
        let left = due - now;
        if left > SPIN {
            std::thread::sleep(left - SPIN);
        } else {
            std::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_caps() {
        assert_eq!(parse_cap("15"), Some(15.0));
        assert_eq!(parse_cap(" 12.5 "), Some(12.5));
        assert_eq!(parse_cap("1000"), Some(240.0));
        assert_eq!(parse_cap("0"), None);
        assert_eq!(parse_cap("-3"), None);
        assert_eq!(parse_cap(""), None);
        assert_eq!(parse_cap("off"), None);
    }

    #[test]
    fn waits_out_the_interval() {
        let start = Instant::now();
        wait_until(start + Duration::from_millis(20));
        let waited = start.elapsed();
        assert!(waited >= Duration::from_millis(20));
        assert!(waited < Duration::from_millis(60), "{waited:?}");
    }
}
