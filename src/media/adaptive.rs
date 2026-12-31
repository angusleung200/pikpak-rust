// Opt-in adaptation has a 1080p ceiling. Ignore short probes and do not
// mistake a full cache (an idle network) for a slow connection.
use super::quality::Choice;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Adaptive {
    cooldown: Option<Instant>,
    trouble: Option<Instant>,
    headroom: Option<Instant>,
    average: Option<f64>,
    last_read: Option<Instant>,
    failed: Vec<usize>,
}

pub struct Observation {
    pub percent: i32,
    pub bytes_per_second: u64,
    pub speed: f64,
    pub ahead: Option<f32>,
}

impl Adaptive {
    pub fn reset(&mut self, now: Instant, seconds: u64) {
        self.cooldown = Some(now + Duration::from_secs(seconds));
        self.average = None;
        self.last_read = None;
        self.headroom = None;
        self.trouble = None;
    }

    pub fn reject(&mut self, index: usize) {
        if !self.failed.contains(&index) {
            self.failed.push(index);
        }
    }

    pub fn sample(
        &mut self,
        now: Instant,
        choices: &[Choice],
        current: usize,
        obs: Observation,
    ) -> Option<usize> {
        if self.cooldown.is_some_and(|until| now < until) {
            return None;
        }
        let active = choices.get(current)?;
        let height = active.height?;
        if obs.bytes_per_second > 0 {
            let rate = obs.bytes_per_second as f64 * 8. / obs.speed.max(0.5);
            self.average = Some(self.average.map_or(rate, |old| old * 0.8 + rate * 0.2));
            self.last_read = Some(now);
        } else if self
            .last_read
            .is_none_or(|then| now.duration_since(then) > Duration::from_secs(2))
        {
            self.average = None;
            self.headroom = None;
        }
        let candidates = choices.iter().enumerate().filter(|(i, c)| {
            *i != current && !self.failed.contains(i) && c.height.is_some_and(|h| h <= 1080)
        });
        let rate = self.average;
        let running_low = obs.ahead.is_some_and(|ahead| ahead < 3.0)
            && active
                .bitrate
                .zip(rate)
                .is_some_and(|(b, r)| r < b as f64 * 0.9);
        if obs.percent < 80 || running_low {
            self.headroom = None;
            let since = *self.trouble.get_or_insert(now);
            if now.duration_since(since) < Duration::from_millis(1800) {
                return None;
            }
            let mut lower: Vec<_> = candidates
                .filter(|(_, c)| c.height.unwrap() < height)
                .collect();
            lower.sort_by_key(|(_, c)| c.height);
            let lowest = *lower.first()?;
            let best = lower
                .into_iter()
                .rev()
                .find(|(_, c)| c.bitrate.zip(rate).is_none_or(|(b, r)| r > b as f64 * 1.15))
                .unwrap_or(lowest);
            return Some(best.0);
        }
        self.trouble = None;
        let higher = candidates
            .filter(|(_, c)| c.height.unwrap() > height)
            .min_by_key(|(_, c)| c.height);
        if obs.percent == 100
            && obs.ahead.is_none_or(|ahead| ahead > 6.)
            && let Some((i, c)) = higher
            && c.bitrate
                .zip(rate)
                .is_some_and(|(b, r)| r > b as f64 * 1.45)
        {
            let since = *self.headroom.get_or_insert(now);
            if now.duration_since(since) >= Duration::from_secs(6) {
                return Some(i);
            }
        } else {
            self.headroom = None;
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn choices() -> Vec<Choice> {
        let rows=[2160,1080,720,360].map(|h|serde_json::json!({"is_visible":true,"link":{"url":format!("https://example.org/{h}")},"video":{"height":h,"bit_rate":h*3000}}));
        super::super::quality::renditions(&serde_json::json!({"medias":rows}))
    }
    fn reading(percent: i32, rate: u64) -> Observation {
        Observation {
            percent,
            bytes_per_second: rate,
            speed: 1.,
            ahead: Some(12.),
        }
    }
    #[test]
    fn sustained_stalls_step_down_and_failed_levels_are_skipped() {
        let now = Instant::now();
        let c = choices();
        let mut a = Adaptive::default();
        assert_eq!(a.sample(now, &c, 1, reading(0, 100_000)), None);
        assert_eq!(
            a.sample(now + Duration::from_secs(2), &c, 1, reading(30, 100_000)),
            Some(3)
        );
        a.reject(3);
        assert_eq!(
            a.sample(now + Duration::from_secs(3), &c, 1, reading(40, 100_000)),
            Some(2)
        );
        a.reset(now, 10);
        assert_eq!(
            a.sample(now + Duration::from_secs(5), &c, 1, reading(5, 0)),
            None
        );
    }
    #[test]
    fn full_buffers_do_not_downshift_and_upgrades_need_stable_headroom() {
        let now = Instant::now();
        let c = choices();
        let mut a = Adaptive::default();
        for tick in 0..=7 {
            assert_eq!(
                a.sample(now + Duration::from_secs(tick), &c, 2, reading(100, 0)),
                None
            );
        }
        for tick in 8..14 {
            assert_eq!(
                a.sample(
                    now + Duration::from_secs(tick),
                    &c,
                    2,
                    reading(100, 1_000_000)
                ),
                None
            );
        }
        assert_eq!(
            a.sample(
                now + Duration::from_secs(14),
                &c,
                2,
                reading(100, 1_000_000)
            ),
            Some(1)
        );
        assert_eq!(
            a.sample(
                now + Duration::from_secs(15),
                &c,
                1,
                reading(100, 1_000_000)
            ),
            None
        );
    }
}
