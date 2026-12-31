// Some on-demand MPEG-TS renditions have a program clock reference (PCR)
// only every few seconds. tsdemux interprets gaps over 500 ms as missing
// content and shortens the timeline, even with continuous audio/video PTS.
// Use spare adaptation-field stuffing on the same video PID to carry extra
// PCRs. Packet sizes, byte offsets, media payloads and source data are unchanged.
use super::*;

const PACKET: usize = 188;
const HZ: u64 = 90_000;
const MASK: u64 = (1 << 33) - 1;

struct Reference {
    pid: u16,
    lead: u64,
    last: u64,
}

#[derive(Default)]
struct Clocks {
    reference: Option<Reference>,
    pending: Option<u64>,
    next_offset: Option<u64>,
}

// Use decode time for reordered pictures, and presentation time when it
// is the only time specified. Reject truncated or invalid PES headers.
fn video_time(pes: &[u8]) -> Option<u64> {
    if pes.get(..3)? != [0, 0, 1]
        || !matches!(pes.get(3)?, 0xe0..=0xef)
        || pes.get(6)? & 0xc0 != 0x80
    {
        return None;
    }
    let (offset, prefix) = match pes.get(7)? >> 6 {
        3 if *pes.get(8)? >= 10 => (14, 1),
        2 if *pes.get(8)? >= 5 => (9, 2),
        _ => return None,
    };
    let stamp = pes.get(offset..offset + 5)?;
    if stamp[0] >> 4 != prefix || stamp[0] & stamp[2] & stamp[4] & 1 == 0 {
        return None;
    }
    Some(
        (u64::from(stamp[0] & 14) << 29)
            | (u64::from(stamp[1]) << 22)
            | (u64::from(stamp[2] & 254) << 14)
            | (u64::from(stamp[3]) << 7)
            | (u64::from(stamp[4]) >> 1),
    )
}

impl Clocks {
    fn packet(&mut self, p: &[u8; PACKET]) -> Option<u64> {
        if p[0] != 0x47 || p[1] & 0x80 != 0 || p[3] & 0xc0 != 0 {
            self.pending = None;
            return None;
        }
        let pid = (u16::from(p[1] & 31) << 8) | u16::from(p[2]);
        if self.reference.as_ref().is_some_and(|r| r.pid != pid) {
            return None;
        }
        let field = if p[3] & 0x20 != 0 {
            usize::from(p[4]) + 1
        } else {
            0
        };
        if field > PACKET - 4 {
            self.pending = None;
            return None;
        }
        let flags = if field >= 2 { p[5] } else { 0 };
        if flags & 0x80 != 0 {
            self.reference = None;
            self.pending = None;
        }
        let start = p[1] & 0x40 != 0 && p[3] & 0x10 != 0;
        let dts = if start {
            video_time(&p[4 + field..])
        } else {
            None
        };
        if flags & 0x10 != 0 {
            self.pending = None;
            if field < 8 {
                return None;
            }
            let clock = (u64::from(u32::from_be_bytes(p[6..10].try_into().unwrap())) << 1)
                | (u64::from(p[10]) >> 7);
            if let Some(time) = dts {
                let lead = time.wrapping_sub(clock) & MASK;
                self.reference = (lead <= 2 * HZ).then_some(Reference {
                    pid,
                    lead,
                    last: clock,
                });
            } else if let Some(reference) = &mut self.reference {
                reference.last = clock;
            }
            return None;
        }
        let reference = self.reference.as_mut()?;
        if start {
            self.pending = dts.map(|time| time.wrapping_sub(reference.lead) & MASK);
        }
        if field < 8 || flags != 0 || p[6..12] != [0xff; 6] {
            return None;
        }
        let candidate = self.pending.take()?;
        let elapsed = candidate.wrapping_sub(reference.last) & MASK;
        // A negative initial PCR is encoded just before the 33-bit wrap.
        // Leave it alone and anchor the first positive clock after rollover.
        // Do not bridge a real gap in decode time or duplicate frequent PCRs.
        let wrap = reference.last > MASK - HZ && candidate < HZ;
        if candidate > MASK - HZ || elapsed < HZ * 14 / 100 || (!wrap && elapsed >= HZ / 2) {
            return None;
        }
        reference.last = candidate;
        Some(candidate)
    }

    fn inspect(&mut self, data: &[u8], offset: u64) -> Vec<(usize, u64)> {
        let mut edits = Vec::new();
        if self.next_offset != Some(offset) {
            self.pending = None;
        }
        self.next_offset = offset.checked_add(data.len() as u64);
        let Some(start) =
            (0..PACKET).find(|&i| (0..3).all(|n| data.get(i + n * PACKET) == Some(&0x47)))
        else {
            self.pending = None;
            return edits;
        };
        if start != 0 {
            self.pending = None;
        }
        for (i, packet) in data[start..].as_chunks::<PACKET>().0.iter().enumerate() {
            if let Some(time) = self.packet(packet) {
                edits.push((start + i * PACKET + 5, time));
            }
        }
        edits
    }
}

fn write_clocks(data: &mut [u8], edits: Vec<(usize, u64)>) {
    for (at, time) in edits {
        data[at] |= 0x10;
        data[at + 1..at + 5].copy_from_slice(&((time >> 1) as u32).to_be_bytes());
        data[at + 5] = ((time as u8) << 7) | 0x7e;
        data[at + 6] = 0;
    }
}

pub(super) fn attach(demux: &gst::Element) {
    let Some(sink) = demux.static_pad("sink") else {
        return;
    };
    let clocks = Mutex::new(Clocks::default());
    sink.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(buffer) = info.buffer_mut() {
            let edits = match buffer.map_readable() {
                Ok(data) => clocks.lock().unwrap().inspect(&data, buffer.offset()),
                Err(_) => return gst::PadProbeReturn::Ok,
            };
            if !edits.is_empty()
                && let Ok(mut data) = buffer.make_mut().map_writable()
            {
                write_clocks(&mut data, edits);
            }
        }
        gst::PadProbeReturn::Ok
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(dts: u64, pcr: Option<u64>) -> [u8; PACKET] {
        let mut p = [0xff; PACKET];
        p[..6].copy_from_slice(&[0x47, 0x41, 0, 0x30, 7, 0]);
        if let Some(clock) = pcr {
            write_clocks(&mut p, vec![(5, clock)]);
        }
        let pes = &mut p[12..];
        pes[..14].copy_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0xc0, 10, 0x31, 0, 1, 0, 1]);
        pes[14..19].copy_from_slice(&[
            0x11 | ((dts >> 29) as u8 & 14),
            (dts >> 22) as u8,
            ((dts >> 14) as u8) | 1,
            (dts >> 7) as u8,
            ((dts << 1) as u8) | 1,
        ]);
        p
    }

    #[test]
    fn only_unused_stuffing_on_the_video_clock_pid_changes() {
        let mut other = packet(99_000, None);
        other[2] = 1;
        let data = [packet(81_000, Some(18_000)), other, packet(99_000, None)].concat();
        let mut output = data.clone();
        let edits = Clocks::default().inspect(&data, 0);
        assert_eq!(edits, [(2 * PACKET + 5, 36_000)]);
        write_clocks(&mut output, edits);
        assert_eq!(&output[..2 * PACKET + 5], &data[..2 * PACKET + 5]);
        assert_eq!(&output[2 * PACKET + 12..], &data[2 * PACKET + 12..]);
        assert_eq!(output[2 * PACKET + 5], 0x10);
        assert_eq!(video_time(&output[2 * PACKET + 12..]), Some(99_000));
        assert!(Clocks::default().inspect(&output, 0).is_empty());
    }

    #[test]
    fn negative_initial_pcr_crosses_zero_without_compressing_the_first_second() {
        let mut c = Clocks::default();
        assert_eq!(c.packet(&packet(0, Some((MASK + 1) - 63_000))), None);
        assert_eq!(c.packet(&packet(54_000, None)), None);
        assert_eq!(c.packet(&packet(64_800, None)), Some(1800));
        assert_eq!(c.packet(&packet(68_400, None)), None);
        assert_eq!(c.packet(&packet(82_800, None)), Some(19_800));
    }

    #[test]
    fn frequent_clocks_true_gaps_and_malformed_or_scrambled_data_are_untouched() {
        let mut c = Clocks::default();
        for i in 0..30 {
            assert_eq!(
                c.packet(&packet(90_000 + 3600 * i, Some(27_000 + 3600 * i))),
                None
            );
        }
        assert_eq!(c.packet(&packet(300_000, None)), None);
        for (index, byte) in [(1, 0xc1), (3, 0xf0), (4, 255), (5, 8), (6, 0), (30, 0)] {
            let mut c = Clocks::default();
            c.packet(&packet(90_000, Some(27_000)));
            let mut bad = packet(108_000, None);
            bad[index] = byte;
            assert_eq!(c.packet(&bad), None);
        }
        assert!(c.inspect(&[0; 400], 0).is_empty());
    }

    #[test]
    fn pending_video_time_cannot_cross_a_seek_or_discontinuity() {
        for seek in [false, true] {
            let mut c = Clocks::default();
            let mut head = packet(108_000, None);
            head[5] = 0x40;
            let block = [packet(90_000, Some(27_000)), head, head].concat();
            assert!(c.inspect(&block, 0).is_empty());
            let mut tail = packet(0, None);
            tail[1] = 1;
            if !seek {
                tail[5] = 0x80;
            }
            let offset = if seek { 50_000 } else { block.len() as u64 };
            assert!(c.inspect(&[tail; 3].concat(), offset).is_empty());
        }
    }

    #[test]
    #[ignore = "requires FFmpeg with libx265, AAC and the GStreamer MPEG-TS demuxer"]
    fn sparse_hevc_clocks_preserve_both_tracks_and_all_450_picture_times() {
        // A position query alone can progress at exactly 1x while 5 seconds
        // of content are consumed in half a second. Measure the actual PES
        // timestamps that reach the decoders, without rendering or sleeping.
        gst::init().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sparse.ts");
        let result = std::process::Command::new("ffmpeg").args([
            "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i",
            "testsrc2=size=240x144:rate=25:duration=18", "-f", "lavfi", "-i",
            "anullsrc=r=44100:cl=stereo:d=18", "-c:v", "libx265", "-preset", "ultrafast",
            "-x265-params", "pools=2:frame-threads=2:keyint=125:min-keyint=125:scenecut=0:bframes=2:log-level=error",
            "-c:a", "aac", "-pcr_period", "5000", "-mpegts_copyts", "1",
        ]).arg(&file).status().unwrap();
        assert!(result.success());
        let pipe = Pipeline(
            gst::parse::launch(concat!(
                "filesrc name=source ! tsdemux name=d ",
                "d. ! video/x-h265 ! queue ! fakesink name=video sync=false async=false ",
                "d. ! audio/mpeg ! queue ! fakesink name=audio sync=false async=false"
            ))
            .unwrap(),
        );
        let bin = pipe.0.downcast_ref::<gst::Bin>().unwrap();
        bin.by_name("source")
            .unwrap()
            .set_property("location", file.to_str().unwrap());
        attach(&bin.by_name("d").unwrap());
        let watch = |name: &str| {
            let stamps = Arc::new(Mutex::new(Vec::new()));
            let ticks = stamps.clone();
            bin.by_name(name)
                .unwrap()
                .static_pad("sink")
                .unwrap()
                .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                    if let Some(t) = info.buffer().and_then(|b| b.dts().or_else(|| b.pts())) {
                        ticks.lock().unwrap().push(t.mseconds());
                    }
                    gst::PadProbeReturn::Ok
                });
            stamps
        };
        let video = watch("video");
        let audio = watch("audio");
        let bus = pipe.0.bus().unwrap();
        pipe.0.set_state(gst::State::Playing).unwrap();
        let end = bus
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(10),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .unwrap();
        assert_eq!(end.type_(), gst::MessageType::Eos);
        assert_eq!(video.lock().unwrap().len(), 450);
        for stream in [video, audio] {
            let times = stream.lock().unwrap();
            assert!(times.is_sorted());
            assert!((17_300..=18_000).contains(&(times.last().unwrap() - times[0])));
        }
    }
}
