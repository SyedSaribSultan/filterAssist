//! Decides how long to rest between files so a long run does not overheat the machine.
//!
//! A small feedback loop. After each file it looks at two signals:
//!   1. what the system says about heat (where available), and
//!   2. whether the model is generating more slowly than its own best speed, which is what
//!      thermal throttling looks like from the inside and works on every machine.
//! Rest time is a multiple of the time just spent working; that multiple rises quickly when
//! the machine is warm and falls slowly when it is cool. Full speed never rests.
use crate::thermal::{Heat, Reading};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode { Auto, Cool, Fast }

impl Mode {
    pub fn parse(s: &str) -> Mode { match s { "cool" => Mode::Cool, "fast" => Mode::Fast, _ => Mode::Auto } }
}

const MAX_RATIO: f64 = 3.0;
const MAX_REST: Duration = Duration::from_secs(30);

pub struct Pacer {
    mode: Mode,
    /// Rest time as a multiple of work time.
    ratio: f64,
    /// Best sustained generation speed seen (tokens per second).
    baseline: f64,
    /// Recent generation speed, smoothed.
    recent: f64,
    samples: u32,
}

#[derive(Debug)]
pub struct Decision {
    pub rest: Duration,
    /// The system says it is critically hot: wait until it recovers before the next file.
    pub hold: bool,
    pub heat: Heat,
    /// Shown to the person, e.g. "Resting: the computer is warm".
    pub reason: Option<&'static str>,
}

impl Pacer {
    pub fn new(mode: Mode) -> Self {
        let ratio = match mode { Mode::Auto => 0.25, Mode::Cool => 1.0, Mode::Fast => 0.0 };
        Pacer { mode, ratio, baseline: 0.0, recent: 0.0, samples: 0 }
    }
    pub fn ratio(&self) -> f64 { self.ratio }

    /// Heat inferred from the model's own speed. The first few files only establish the baseline.
    fn speed_heat(&mut self, tokens_per_second: Option<f64>) -> Heat {
        let Some(speed) = tokens_per_second.filter(|s| s.is_finite() && *s > 0.0) else { return Heat::Normal };
        self.samples += 1;
        self.recent = if self.samples == 1 { speed } else { 0.5 * self.recent + 0.5 * speed };
        if self.samples <= 3 { self.baseline = self.baseline.max(speed); return Heat::Normal; }
        self.baseline = self.baseline.max(self.recent);
        let fraction = self.recent / self.baseline;
        if fraction < 0.6 { Heat::Hot } else if fraction < 0.8 { Heat::Warm } else { Heat::Normal }
    }

    pub fn next(&mut self, work: Duration, reading: &Reading, tokens_per_second: Option<f64>) -> Decision {
        let from_speed = self.speed_heat(tokens_per_second);
        let from_system = reading.heat.unwrap_or(Heat::Normal);
        let heat = from_system.max(from_speed);
        // Full speed is the person's choice to never pause. The system still protects the chip by itself.
        if self.mode == Mode::Fast { return Decision { rest: Duration::ZERO, hold: false, heat, reason: None }; }
        let saving_power = reading.on_battery || reading.low_power;

        let floor = if self.mode == Mode::Cool { 1.0 } else if saving_power { 0.75 } else { 0.0 };
        self.ratio = match heat {
            Heat::Normal => self.ratio - 0.1,
            Heat::Warm => self.ratio + 0.25,
            Heat::Hot => (self.ratio + 0.75).max(1.0),
            Heat::Critical => MAX_RATIO,
        }.clamp(floor, MAX_RATIO);

        let rest = work.mul_f64(self.ratio).min(MAX_REST);
        let reason = if rest < Duration::from_millis(500) && heat < Heat::Critical { None } else {
            Some(match heat {
                Heat::Critical => "Paused: the computer is very hot",
                Heat::Hot => "Resting: the computer is hot",
                Heat::Warm if from_system >= Heat::Warm => "Resting: the computer is warm",
                Heat::Warm => "Resting: the model is slowing down, a sign of heat",
                Heat::Normal if self.mode == Mode::Cool => "Resting: cool and quiet mode",
                Heat::Normal if saving_power && self.ratio <= 0.76 => "Resting: saving battery",
                Heat::Normal => "Resting: cooling down",
            })
        };
        Decision { rest, hold: from_system == Heat::Critical, heat, reason }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(heat: Option<Heat>, on_battery: bool) -> Reading { Reading { heat, source: "test", on_battery, low_power: false } }
    const WORK: Duration = Duration::from_secs(4);

    #[test]
    fn auto_relaxes_to_no_rest_when_cool() {
        let mut p = Pacer::new(Mode::Auto);
        for _ in 0..5 { p.next(WORK, &reading(Some(Heat::Normal), false), Some(40.0)); }
        let d = p.next(WORK, &reading(Some(Heat::Normal), false), Some(40.0));
        assert_eq!(d.rest, Duration::ZERO);
        assert!(d.reason.is_none());
    }

    #[test]
    fn warmth_raises_rest_and_coolness_lowers_it_slowly() {
        let mut p = Pacer::new(Mode::Auto);
        let before = p.ratio();
        p.next(WORK, &reading(Some(Heat::Warm), false), None);
        p.next(WORK, &reading(Some(Heat::Warm), false), None);
        let warm = p.ratio();
        assert!(warm > before);
        p.next(WORK, &reading(Some(Heat::Normal), false), None);
        assert!(p.ratio() < warm && p.ratio() > before, "backs off more slowly than it ramps up");
    }

    #[test]
    fn hot_rests_at_least_as_long_as_the_work() {
        let mut p = Pacer::new(Mode::Auto);
        let d = p.next(WORK, &reading(Some(Heat::Hot), false), None);
        assert!(d.rest >= WORK);
        assert_eq!(d.reason, Some("Resting: the computer is hot"));
    }

    #[test]
    fn critical_holds_and_caps_rest() {
        let mut p = Pacer::new(Mode::Auto);
        let d = p.next(Duration::from_secs(60), &reading(Some(Heat::Critical), false), None);
        assert!(d.hold);
        assert_eq!(d.rest, MAX_REST);
    }

    #[test]
    fn a_falling_model_speed_counts_as_heat_without_any_sensor() {
        let mut p = Pacer::new(Mode::Auto);
        for _ in 0..4 { p.next(WORK, &reading(None, false), Some(40.0)); }
        let mut last = p.next(WORK, &reading(None, false), Some(20.0));
        for _ in 0..3 { last = p.next(WORK, &reading(None, false), Some(20.0)); }
        assert!(last.heat >= Heat::Warm);
        assert!(last.rest > Duration::ZERO);
    }

    #[test]
    fn battery_keeps_a_minimum_rest_in_auto_only() {
        let mut auto = Pacer::new(Mode::Auto);
        let mut fast = Pacer::new(Mode::Fast);
        for _ in 0..10 { auto.next(WORK, &reading(Some(Heat::Normal), true), None); fast.next(WORK, &reading(Some(Heat::Normal), true), None); }
        assert!(auto.ratio() >= 0.75);
        assert_eq!(fast.ratio(), 0.0);
    }

    #[test]
    fn cool_mode_always_rests() {
        let mut cool = Pacer::new(Mode::Cool);
        for _ in 0..20 { cool.next(WORK, &reading(Some(Heat::Normal), false), None); }
        assert!(cool.ratio() >= 1.0);
    }

    #[test]
    fn full_speed_never_rests() {
        let mut p = Pacer::new(Mode::Fast);
        for heat in [None, Some(Heat::Normal), Some(Heat::Warm), Some(Heat::Hot), Some(Heat::Critical)] {
            for on_battery in [false, true] {
                // The falling speed would count as heat in the other modes.
                for speed in [40.0, 40.0, 40.0, 5.0, 5.0] {
                    let d = p.next(WORK, &reading(heat, on_battery), Some(speed));
                    assert_eq!((d.rest, d.hold, d.reason), (Duration::ZERO, false, None));
                }
            }
        }
    }
}
