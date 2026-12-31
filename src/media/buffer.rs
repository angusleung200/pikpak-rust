// Time ranges are preferred. When a progressive source only reports bytes,
// the on-screen spans are estimates based on the position in the file.
use super::*;
pub const CAPACITY: u64 = 64 * 1024 * 1024;
pub const SCALE: i32 = 1_000_000;
pub type Spans = Vec<(i32, i32)>;

pub fn normalize(parts: impl IntoIterator<Item = (i64, i64)>, length: i64) -> Spans {
    if length <= 0 {
        return Vec::new();
    }
    let scale = |v: i64| (v.min(length) as f64 * SCALE as f64 / length as f64).round() as i32;
    let mut spans: Vec<_> = parts
        .into_iter()
        .filter(|(a, b)| *a >= 0 && b > a && *a < length)
        .map(|(a, b)| (scale(a), scale(b)))
        .filter(|(a, b)| b > a)
        .collect();
    spans.sort_unstable();
    let mut merged: Spans = Vec::new();
    for (a, b) in spans {
        if let Some(prev) = merged.last_mut()
            && a <= prev.1
        {
            prev.1 = prev.1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    merged
}

fn pipeline_spans(pipeline: &gst::Element) -> Spans {
    for format in [gst::Format::Time, gst::Format::Percent] {
        let mut query = gst::query::Buffering::new(format);
        if !pipeline.query(&mut query) {
            continue;
        }
        let length = match query.format() {
            gst::Format::Percent => SCALE as i64,
            gst::Format::Time => pipeline
                .query_duration::<gst::ClockTime>()
                .map_or(0, |v| v.nseconds() as i64),
            _ => continue,
        };
        let (a, b, _) = query.range();
        let parts = query
            .ranges()
            .map(|(a, b)| (a.value(), b.value()))
            .chain(std::iter::once((a.value(), b.value())));
        let ranges = normalize(parts, length);
        if !ranges.is_empty() {
            return ranges;
        }
    }
    Vec::new()
}

#[derive(Default)]
pub struct Monitor {
    pub ranges: Option<crate::thumbnails::CachedInput>,
    sampled: Option<Instant>,
    last: Spans,
}
impl Monitor {
    pub fn invalidate(&mut self) {
        self.last.clear();
        self.sampled = None;
    }
    pub fn changed(&mut self, pipeline: &gst::Element) -> Option<Spans> {
        if self
            .sampled
            .is_some_and(|t| t.elapsed() < Duration::from_millis(350))
        {
            return None;
        }
        self.sampled = Some(Instant::now());
        let next = match &self.ranges {
            Some(input) => input.coverage()?,
            None => pipeline_spans(pipeline),
        };
        if next == self.last {
            return None;
        }
        self.last = next.clone();
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffering_preserves_holes_and_discards_unknown_ranges() {
        assert_eq!(
            normalize(
                [
                    (50, 60),
                    (22, 40),
                    (0, 22),
                    (-1, -1),
                    (55, 62),
                    (91, 128),
                    (134, 140)
                ],
                100
            ),
            vec![(0, 400000), (500000, 620000), (910000, 1000000)]
        );
        assert!(normalize([(0, 42)], -1).is_empty());
        assert!(normalize([(-1, -1), (67, 43)], 100).is_empty());
    }
}
