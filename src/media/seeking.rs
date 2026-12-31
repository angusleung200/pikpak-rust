// A file demuxer may land at an earlier keyframe, or (notably for HEVC
// transport streams) start on a predicted picture with no references.
// Decode a lead-in, but clip both tracks to the requested presentation time.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Format {
    #[default]
    Other,
    Transport,
    Program,
    Flash,
    Adaptive,
}

#[derive(Default)]
struct State {
    format: Format,
    origin: Option<gst::ClockTime>,
    request: Option<Request>,
    retry: bool,
}

#[derive(Clone, Copy)]
struct Request {
    id: gst::Seqnum,
    target: gst::ClockTime,
    lead: u64,
    rate: f64,
}

#[derive(Default)]
pub(crate) struct Seeker(Arc<Mutex<State>>);

impl Seeker {
    pub fn attach(pipeline: &gst::Element) -> Self {
        let seeker = Self::default();
        let Some(bin) = pipeline.downcast_ref::<gst::Bin>() else {
            return seeker;
        };
        let state = seeker.0.clone();
        bin.connect_deep_element_added(move |_, _, element| {
            let Some(factory) = element.factory() else {
                return;
            };
            let name = factory.name();
            if name.starts_with("avdec_") {
                if element.has_property_with_type("output-corrupt", bool::static_type()) {
                    element.set_property("output-corrupt", false);
                }
                if element.has_property_with_type("discard-corrupted-frames", bool::static_type()) {
                    element.set_property("discard-corrupted-frames", true);
                }
            }
            if matches!(name.as_str(), "h264parse" | "h265parse")
                && state.lock().unwrap().format == Format::Transport
                && let Some(src) = element.static_pad("src")
            {
                guard_keyframes(&src, state.clone(), name == "h265parse");
            }
            let format = match name.as_str() {
                "hlsdemux" | "hlsdemux2" | "dashdemux" | "dashdemux2" => Format::Adaptive,
                "tsdemux" => Format::Transport,
                "mpegpsdemux" => Format::Program,
                "flvdemux" => Format::Flash,
                _ => return,
            };
            let mut track = state.lock().unwrap();
            if track.format == Format::Adaptive {
                return;
            }
            track.format = format;
            drop(track);
            if format == Format::Transport {
                super::transport::attach(element);
            }
            if format == Format::Adaptive {
                return;
            }
            let state = state.clone();
            element.connect_pad_added(move |_, pad| {
                let state = state.clone();
                pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
                    if let Some(event) = info.event_mut()
                        && let gst::EventView::Segment(seg) = event.view()
                        && let Some(time) = seg.segment().downcast_ref::<gst::ClockTime>()
                        && let Some(clipped) = state.lock().unwrap().clip(time, event.seqnum())
                    {
                        *event = gst::event::Segment::builder(&clipped)
                            .seqnum(event.seqnum())
                            .build();
                    }
                    gst::PadProbeReturn::Ok
                });
            });
        });
        seeker
    }

    pub fn seek(&self, pipeline: &gst::Element, speed: f64, target: gst::ClockTime) -> bool {
        let lead = match self.0.lock().unwrap().format {
            Format::Transport => 6,
            Format::Program => 3,
            _ => 0,
        };
        self.issue(pipeline, speed, target, lead)
    }

    pub fn is_flash(&self) -> bool {
        self.0.lock().unwrap().format == Format::Flash
    }

    pub fn is_transport(&self) -> bool {
        self.0.lock().unwrap().format == Format::Transport
    }

    pub fn needs_preroll(&self) -> bool {
        matches!(
            self.0.lock().unwrap().format,
            Format::Transport | Format::Program | Format::Flash
        )
    }

    // Run on the owning player/preview thread, never inside a streaming probe.
    pub fn retry(&self, pipeline: &gst::Element) -> Result<bool> {
        let request = {
            let mut state = self.0.lock().unwrap();
            if !std::mem::take(&mut state.retry) {
                return Ok(false);
            }
            state.request.context("Missing seek target")?
        };
        let longer = match request.lead {
            0..=6 => 18,
            7..=18 => 40,
            _ => anyhow::bail!("No clean keyframe near the requested position"),
        };
        anyhow::ensure!(
            request.target > gst::ClockTime::from_seconds(request.lead)
                && self.issue(pipeline, request.rate, request.target, longer),
            "Cannot locate the preceding keyframe"
        );
        Ok(true)
    }

    fn issue(
        &self,
        pipeline: &gst::Element,
        speed: f64,
        target: gst::ClockTime,
        lead: u64,
    ) -> bool {
        let mut state = self.0.lock().unwrap();
        let mut flags = gst::SeekFlags::FLUSH;
        if state.format != Format::Transport {
            flags |= gst::SeekFlags::ACCURATE;
        }
        let event = gst::event::Seek::new(
            speed,
            flags,
            gst::SeekType::Set,
            target.saturating_sub(gst::ClockTime::from_seconds(lead)),
            gst::SeekType::None,
            gst::ClockTime::NONE,
        );
        state.retry = false;
        state.request = Some(Request {
            id: event.seqnum(),
            target,
            lead,
            rate: speed,
        });
        drop(state);
        pipeline.send_event(event)
    }
}

impl State {
    fn clip(
        &mut self,
        segment: &gst::FormattedSegment<gst::ClockTime>,
        seqnum: gst::Seqnum,
    ) -> Option<gst::FormattedSegment<gst::ClockTime>> {
        let start = segment.start()?;
        let time = segment.time()?;
        if self.format == Format::Adaptive {
            return None;
        }
        let origin = *self.origin.get_or_insert(if self.format == Format::Flash {
            gst::ClockTime::ZERO
        } else {
            time
        });
        let mut clipped = segment.clone();
        if let Some(Request { id, target, .. }) = self.request {
            if id != seqnum {
                return None;
            }
            let position = start.checked_add(target.checked_add(origin)?.checked_sub(time)?)?;
            if segment.stop().is_some_and(|stop| position >= stop) {
                return None;
            }
            clipped.set_start(position);
            clipped.set_position(position);
            clipped.set_time(target);
        } else {
            clipped.set_time(time.saturating_sub(origin));
        }
        Some(clipped)
    }
}

// A TS byte seek can start part way through a group of pictures. Do not
// send dependent pictures to a decoder that no longer has their references.
// If the entire lead-in was too short, ask the owner to extend it.
fn guard_keyframes(pad: &gst::Pad, state: Arc<Mutex<State>>, hevc: bool) {
    let pending = Mutex::new(None);
    pad.add_probe(
        gst::PadProbeType::EVENT_DOWNSTREAM | gst::PadProbeType::BUFFER,
        move |_, info| {
            let mut pending = pending.lock().unwrap();
            if let Some(event) = info.event()
                && let gst::EventView::Segment(seg) = event.view()
            {
                let state = state.lock().unwrap();
                *pending = state
                    .request
                    .filter(|seek| state.format == Format::Transport && seek.id == event.seqnum())
                    .and_then(|seek| {
                        Some((
                            seek.id,
                            seg.segment().downcast_ref::<gst::ClockTime>()?.start()?,
                        ))
                    });
            }
            let (Some((id, goal)), Some(buffer)) = (*pending, info.buffer()) else {
                return gst::PadProbeReturn::Ok;
            };
            let flags = buffer.flags();
            // h265parse may prepend cached parameter sets to a dependent
            // picture just after a flush, clearing its DELTA_UNIT flag.
            let delta = flags.contains(gst::BufferFlags::DELTA_UNIT)
                || (hevc
                    && flags.contains(gst::BufferFlags::DISCONT)
                    && !flags.contains(gst::BufferFlags::HEADER));
            if buffer
                .pts()
                .is_some_and(|pts| pts.saturating_sub(goal) > gst::ClockTime::from_mseconds(100))
            {
                let mut state = state.lock().unwrap();
                if state.request.is_some_and(|seek| seek.id == id) {
                    state.retry = true;
                }
                *pending = None;
            }
            if delta {
                return gst::PadProbeReturn::Drop;
            }
            *pending = None;
            gst::PadProbeReturn::Ok
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_tracks_start_at_the_same_requested_time_after_decoder_preroll() {
        gst::init().unwrap();
        let mut state = State {
            format: Format::Transport,
            ..State::default()
        };
        let mut segment = gst::FormattedSegment::<gst::ClockTime>::new();
        let ms = gst::ClockTime::from_mseconds;
        segment.set_start(ms(780));
        segment.set_time(ms(780));
        let initial = state.clip(&segment, gst::Seqnum::next()).unwrap();
        assert_eq!(initial.to_stream_time(ms(780)), Some(ms(0)));

        let id = gst::Seqnum::next();
        state.request = Some(Request {
            id,
            target: ms(31_250),
            rate: 1.,
            lead: 6,
        });
        for first in [22_000, 22_080] {
            segment.set_start(ms(first));
            segment.set_time(ms(first));
            let clipped = state.clip(&segment, id).unwrap();
            assert_eq!(clipped.start(), Some(ms(32_030)));
            assert_eq!(clipped.position(), clipped.start());
            assert_eq!(clipped.to_stream_time(ms(32_030)), Some(ms(31_250)));
            assert_eq!(clipped.to_running_time(ms(32_030)), Some(ms(0)));
        }
        assert!(state.clip(&segment, gst::Seqnum::next()).is_none());
        segment.set_stop(ms(25_000));
        assert!(state.clip(&segment, id).is_none());
    }

    #[test]
    fn adaptive_segments_keep_their_own_timestamp_mapping() {
        gst::init().unwrap();
        let mut state = State {
            format: Format::Adaptive,
            ..State::default()
        };
        let segment = gst::FormattedSegment::<gst::ClockTime>::new();
        assert!(state.clip(&segment, gst::Seqnum::next()).is_none());
        assert_eq!(state.origin, None);
    }
}
