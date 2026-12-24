//! The timebase a node keeps UTC on: GPS time from its own fix, or another node's clock, taken
//! from the second that node's packets start in, which their headers name. Times are microseconds:
//! `local` on the node's own timer, the timebase's since 1970.

use crate::packet::{Header, Source, Timebase};
use crate::schedule::{FLOOR_US, GUARD_US, ROUND_US, round_at};
use crate::table::NEIGHBOUR_ROUNDS;

const SECOND_US: i64 = 1_000_000;
/// A node's first sweep, and one after it lost its timebase's root, last this long, which spans
/// every node's floor.
pub const SWEEP_US: i64 = 3 * ROUND_US;
/// A first sweep lasts only this long where the RTC holds the time. The clock the node then
/// starts is on UTC to about a second, and gives way to any it hears that ranks above it.
pub const RTC_SWEEP_US: i64 = 10 * SECOND_US;
/// Hearing nothing closer to its timebase's root for this long makes a node sweep, and a sweep
/// that hears nothing closer makes it its own root.
pub const LOST_US: i64 = NEIGHBOUR_ROUNDS * ROUND_US;
/// The node's own GPS time counts as GPS this long after a fix last refined it.
pub const GPS_STALE_US: i64 = 30 * 60 * 1_000_000;
/// A node whose RTC holds the time refuses a timebase further than this from it (owner,
/// 2026-10-04). An RTC drifts a couple of seconds a day, so it holds for months without a fix.
pub const UTC_BOUND_US: i64 = 5 * 60 * 1_000_000;
/// How long a packet that would move the clock further than a guard waits for a second that
/// agrees: past a floor, so that a lone neighbour's next packet comes within it.
pub const AGREE_US: i64 = FLOOR_US + ROUND_US;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Taken {
    /// The packet's timebase ranks above the node's, which moved to it.
    Adopted,
    /// The packet was closer to the node's timebase's root, and set its clock.
    Refined,
    /// The packet would have moved the clock further than a guard, and waits for a second, from
    /// another sender or a later round, that agrees.
    Held,
    /// The packet's timebase is further than [`UTC_BOUND_US`] from the node's RTC, or started
    /// from a boot while the RTC holds the time.
    Refused,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct Arrival {
    pub taken: Taken,
    /// How far outside the second its header names the packet started by the node's clock,
    /// before it was taken, when both are on the same source: 0 within it, and positive late.
    pub late_us: Option<i64>,
}

pub struct Clock {
    own: u8,
    /// Local time minus timebase time, and the timebase.
    clock: Option<(i64, Timebase)>,
    /// From the node's own fix: local time minus UTC, and the local time a fix last refined it.
    gps: Option<(i64, i64)>,
    /// When the node started, which its first sweep counts from.
    started: i64,
    /// When a first or lost sweep ends.
    sweep_until: Option<i64>,
    /// When a packet closer to the timebase's root was last taken.
    upstream: i64,
    /// Local time minus UTC, from the RTC, while it holds the time.
    rtc: Option<i64>,
    /// A packet that would have moved the clock further than a guard.
    held: Option<Held>,
}

/// A packet that would move the clock further than a guard, until a second agrees.
#[derive(Clone, Copy)]
struct Held {
    /// Local time minus timebase time, as the packet put it.
    offset: i64,
    source: Source,
    sender: u8,
    round: i64,
    /// The local time it stops waiting.
    until: i64,
}

impl Clock {
    /// A node starting at local time `now`, which sweeps first.
    #[must_use]
    pub fn new(own: u8, now: i64) -> Self {
        Self {
            own,
            clock: None,
            gps: None,
            started: now,
            sweep_until: Some(now + SWEEP_US),
            upstream: now,
            rtc: None,
            held: None,
        }
    }

    /// Moves the node to id `own`. A clock it was the root of stays its own.
    pub fn renumber(&mut self, own: u8) {
        if let Some((_, timebase)) = &mut self.clock
            && timebase.source.root() == Some(self.own)
            && timebase.hops == 0
        {
            timebase.source = match timebase.source {
                Source::Boot(_) => Source::Boot(own),
                _ => Source::Node(own),
            };
        }
        self.own = own;
    }

    /// Takes the node's GPS time: local time minus UTC, and the local time a fix last refined it.
    pub fn gps(&mut self, offset: i64, refined: i64) {
        self.gps = Some((offset, refined));
    }

    fn live_gps(&self, now: i64) -> Option<i64> {
        self.gps
            .filter(|&(_, refined)| now - refined <= GPS_STALE_US)
            .map(|(offset, _)| offset)
    }

    /// The node's own clock, started from UTC when `utc`, else from its boot.
    fn root(&self, utc: bool) -> Timebase {
        Timebase {
            source: if utc {
                Source::Node(self.own)
            } else {
                Source::Boot(self.own)
            },
            hops: 0,
        }
    }

    fn is_lost(&self, now: i64) -> bool {
        self.clock.is_some_and(|(_, timebase)| timebase.hops > 0) && now - self.upstream > LOST_US
    }

    /// Ends and starts first and lost sweeps and ages the GPS time. `rtc` is the RTC's UTC at
    /// `now`, which a node that heard nobody starts its own clock from. Call it before reading
    /// the clock.
    pub fn tick(&mut self, now: i64, rtc: Option<i64>) {
        self.rtc = rtc.map(|utc| now - utc);
        if let Some(offset) = self.live_gps(now) {
            self.clock = Some((
                offset,
                Timebase {
                    source: Source::Gps,
                    hops: 0,
                },
            ));
            self.sweep_until = None;
            return;
        }
        if let Some((offset, timebase)) = self.clock
            && timebase.source == Source::Gps
            && timebase.hops == 0
        {
            self.clock = Some((offset, self.root(true)));
        }
        if self.clock.is_none() && rtc.is_some() {
            let ends = self.started + RTC_SWEEP_US;
            self.sweep_until = self.sweep_until.map(|until| until.min(ends));
        }
        if let Some(until) = self.sweep_until {
            if now >= until {
                self.sweep_until = None;
                match self.clock {
                    None => {
                        self.clock = Some((now - rtc.unwrap_or(now), self.root(rtc.is_some())));
                    }
                    Some((offset, timebase)) if self.is_lost(now) => {
                        self.clock = Some((offset, self.root(timebase.source.is_utc())));
                    }
                    Some(_) => {}
                }
            }
            return;
        }
        if self.is_lost(now) {
            self.sweep_until = Some(now + SWEEP_US);
        }
    }

    /// Takes a packet whose transmission started at local time `start`, in the second its header
    /// names on its sender's timebase. One that would move the clock further than a guard waits for
    /// a second that agrees: it was replayed, or one of the two clocks is adrift.
    pub fn arrival(&mut self, header: &Header, start: i64, now: i64) -> Arrival {
        // What the header leaves open: any offset that puts the start in the second it names.
        let latest = start - i64::from(header.base) * SECOND_US;
        let earliest = latest - SECOND_US + 1;
        let middle = latest - SECOND_US / 2;
        let late = self.clock.map(|(mine, _)| {
            let nearest = mine.clamp(earliest, latest);
            (nearest, nearest - mine)
        });
        let late_us = self
            .clock
            .filter(|(_, timebase)| timebase.source == header.timebase.source)
            .and(late.map(|(_, late)| late));
        let theirs = header.timebase;
        let mut taken = if self.live_gps(now).is_some() {
            Taken::Ignored
        } else {
            match self.clock {
                None => Taken::Adopted,
                Some((_, mine)) if theirs.source.outranks(mine.source) => Taken::Adopted,
                Some((_, mine)) if theirs.source == mine.source && theirs.hops < mine.hops => {
                    Taken::Refined
                }
                Some(_) => Taken::Ignored,
            }
        };
        if taken != Taken::Ignored
            && let Some(rtc) = self.rtc
            && (!theirs.source.is_utc() || (middle - rtc).abs() > UTC_BOUND_US)
        {
            taken = Taken::Refused;
        }
        // Within a guard the clock moves only as far as the header's second needs, so packets
        // at different places in their seconds narrow it down.
        let near = late
            .filter(|(_, late)| late.abs() <= GUARD_US)
            .map(|(nearest, _)| nearest);
        let round = round_at(header.start());
        if matches!(taken, Taken::Adopted | Taken::Refined)
            && self.clock.is_some()
            && near.is_none()
            && !self.agrees(header, middle, round, now)
        {
            self.held = Some(Held {
                offset: middle,
                source: theirs.source,
                sender: header.sender,
                round,
                until: now + AGREE_US,
            });
            taken = Taken::Held;
        }
        if matches!(taken, Taken::Adopted | Taken::Refined) {
            // A clock rooted at this node's id is its own, kept by others while it restarted.
            let timebase = if theirs.source.root() == Some(self.own) {
                Timebase {
                    source: theirs.source,
                    hops: 0,
                }
            } else {
                theirs.next_hop()
            };
            self.clock = Some((near.unwrap_or(middle), timebase));
            self.upstream = now;
            self.held = None;
        }
        if taken == Taken::Adopted {
            self.sweep_until = None;
        }
        Arrival { taken, late_us }
    }

    /// Whether a packet held earlier agrees with this one, which puts the timebase at `offset`
    /// and was sent in `round`: on the same source, within a guard, from another sender or a
    /// later round, and in time.
    fn agrees(&self, header: &Header, offset: i64, round: i64, now: i64) -> bool {
        self.held.is_some_and(|held| {
            held.source == header.timebase.source
                && (offset - held.offset).abs() <= GUARD_US
                && (held.sender != header.sender || round > held.round)
                && now <= held.until
        })
    }

    /// The timebase's time at local time `local`, and the timebase.
    #[must_use]
    pub fn at(&self, local: i64) -> Option<(i64, Timebase)> {
        self.clock
            .map(|(offset, timebase)| (local - offset, timebase))
    }

    /// The timebase's time when the node started, which its first sweep counts from.
    #[must_use]
    pub fn started(&self) -> Option<i64> {
        self.at(self.started).map(|(time, _)| time)
    }

    /// The local time the timebase reaches `time`.
    #[must_use]
    pub fn local(&self, time: i64) -> Option<i64> {
        self.clock.map(|(offset, _)| time + offset)
    }

    /// Whether the node is in a first or lost sweep at local time `now`.
    #[must_use]
    pub fn is_sweeping(&self, now: i64) -> bool {
        self.sweep_ends(now).is_some()
    }

    /// The local time the sweep under way at `now` ends.
    #[must_use]
    pub fn sweep_ends(&self, now: i64) -> Option<i64> {
        self.sweep_until.filter(|&until| now < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packet's start in `round`, a second apart for each sender, in the middle of its
    /// second, where a header puts it.
    fn packet_start(round: i64, id: u8) -> i64 {
        round * ROUND_US + i64::from(id) * SECOND + SECOND / 2
    }

    const SECOND: i64 = 1_000_000;
    /// A UTC time in 2026, and a round there.
    const UTC: i64 = 1_790_000_000 * SECOND;

    fn header(sender: u8, source: Source, hops: u8, start: i64) -> Header {
        let header = Header::new(sender, Timebase { source, hops }, start);
        assert_eq!(header.start(), start);
        header
    }

    /// A node whose timer reads `skew` more than the timebase hears `from`'s packet in the round
    /// after `now`.
    fn sent(clock: &mut Clock, from: u8, source: Source, hops: u8, skew: i64, now: i64) -> Arrival {
        let round = crate::schedule::round_at(now - skew) + 1;
        let start = packet_start(round, from);
        clock.arrival(&header(from, source, hops, start), start + skew, now)
    }

    #[test]
    fn a_node_that_hears_nobody_starts_its_own_clock_from_the_rtc_soon() {
        let mut clock = Clock::new(24, 0);
        clock.tick(0, Some(UTC));
        assert_eq!(clock.sweep_ends(0), Some(RTC_SWEEP_US));
        clock.tick(RTC_SWEEP_US - 1, Some(UTC));
        assert!(clock.is_sweeping(RTC_SWEEP_US - 1));
        assert_eq!(clock.at(0), None);
        clock.tick(RTC_SWEEP_US, Some(UTC));
        assert!(!clock.is_sweeping(RTC_SWEEP_US));
        let (time, timebase) = clock.at(RTC_SWEEP_US).unwrap();
        assert_eq!(time, UTC);
        assert_eq!(timebase.source, Source::Node(24));
    }

    #[test]
    fn a_node_without_rtc_time_starts_a_boot_clock_that_any_utc_clock_outranks() {
        let mut clock = Clock::new(0, 0);
        clock.tick(SWEEP_US, None);
        let (time, timebase) = clock.at(SWEEP_US).unwrap();
        assert_eq!(time, SWEEP_US);
        assert_eq!(timebase.source, Source::Boot(0));
        let arrival = sent(&mut clock, 30, Source::Node(30), 0, 7, SWEEP_US + SECOND);
        assert_eq!(arrival.taken, Taken::Adopted);
        assert_eq!(clock.at(0).unwrap().1.source, Source::Node(30));
    }

    #[test]
    fn a_boot_root_that_loses_its_upstream_keeps_a_boot_clock() {
        let mut clock = Clock::new(28, 0);
        sent(&mut clock, 24, Source::Boot(24), 0, 0, SECOND);
        clock.tick(SECOND + LOST_US + 1, None);
        clock.tick(SECOND + LOST_US + 1 + SWEEP_US, None);
        assert_eq!(clock.at(0).unwrap().1.source, Source::Boot(28));
    }

    #[test]
    fn a_node_restarted_without_rtc_time_takes_back_the_utc_clock_others_kept() {
        let mut clock = Clock::new(0, 0);
        clock.tick(SWEEP_US, None);
        let now = SWEEP_US + SECOND;
        let arrival = sent(&mut clock, 3, Source::Node(0), 1, -UTC, now);
        assert_eq!(
            arrival.taken,
            Taken::Held,
            "a move of decades waits for a second"
        );
        let arrival = sent(&mut clock, 4, Source::Node(0), 1, -UTC, now + SECOND);
        assert_eq!(arrival.taken, Taken::Adopted);
        assert_eq!(
            clock.at(0).unwrap().1,
            Timebase {
                source: Source::Node(0),
                hops: 0
            }
        );
    }

    #[test]
    fn a_node_takes_a_heard_clock_and_keeps_to_the_lowest_root() {
        let mut clock = Clock::new(28, 0);
        let skew = 5 * SECOND;
        let arrival = sent(&mut clock, 24, Source::Node(24), 0, skew, SECOND);
        assert_eq!(arrival.taken, Taken::Adopted);
        assert!(
            !clock.is_sweeping(SECOND),
            "a timebase ends the first sweep"
        );
        assert_eq!(clock.local(UTC), Some(UTC + skew));
        assert_eq!(
            clock.at(0).unwrap().1,
            Timebase {
                source: Source::Node(24),
                hops: 1
            }
        );

        assert_eq!(
            sent(&mut clock, 30, Source::Node(30), 0, 0, 2 * SECOND).taken,
            Taken::Ignored
        );
        let arrival = sent(&mut clock, 3, Source::Node(3), 0, 12 * SECOND, 3 * SECOND);
        assert_eq!(
            arrival.taken,
            Taken::Held,
            "seven seconds' move waits for a second"
        );
        let arrival = sent(
            &mut clock,
            4,
            Source::Node(3),
            1,
            12 * SECOND,
            3 * SECOND + 1,
        );
        assert_eq!(arrival.taken, Taken::Adopted);
        assert_eq!(clock.local(UTC), Some(UTC + 12 * SECOND));
        assert_eq!(
            sent(&mut clock, 9, Source::Gps, 4, 0, 4 * SECOND).taken,
            Taken::Held
        );
        assert_eq!(
            sent(&mut clock, 10, Source::Gps, 4, 0, 4 * SECOND + 1).taken,
            Taken::Adopted
        );
    }

    /// Hears a packet of the timebase `clock` keeps, `after` its second began by the clock.
    fn after_second(clock: &mut Clock, from: u8, hops: u8, after: i64, now: i64) -> Arrival {
        let timebase = Timebase {
            source: Source::Gps,
            hops,
        };
        let named = UTC + now.div_euclid(SECOND) * SECOND;
        let header = Header::new(from, timebase, named);
        clock.arrival(&header, clock.local(named).unwrap() + after, now)
    }

    #[test]
    fn a_clock_is_refined_only_from_closer_to_its_root() {
        let mut clock = Clock::new(28, 0);
        sent(&mut clock, 9, Source::Gps, 2, 0, SECOND);
        let late = SECOND + 300_000;
        assert_eq!(
            after_second(&mut clock, 10, 3, late, 2 * SECOND),
            Arrival {
                taken: Taken::Ignored,
                late_us: Some(300_001)
            }
        );
        assert_eq!(clock.local(UTC), Some(UTC));
        assert_eq!(
            after_second(&mut clock, 11, 1, late, 3 * SECOND),
            Arrival {
                taken: Taken::Refined,
                late_us: Some(300_001)
            }
        );
        assert_eq!(clock.at(0).unwrap().1.hops, 2);
    }

    #[test]
    fn a_clock_moves_only_as_far_as_the_second_named_needs() {
        let mut clock = Clock::new(28, 0);
        sent(&mut clock, 9, Source::Gps, 2, 0, SECOND);
        for after in [0, SECOND / 2, SECOND - 1] {
            let arrival = after_second(&mut clock, 9, 1, after, 2 * SECOND);
            assert_eq!(arrival.taken, Taken::Refined);
            assert_eq!(arrival.late_us, Some(0));
            assert_eq!(clock.local(UTC), Some(UTC), "within the second");
        }
        let early = after_second(&mut clock, 9, 1, -200_000, 3 * SECOND);
        assert_eq!(early.late_us, Some(-200_000));
        assert_eq!(clock.local(UTC), Some(UTC - 200_000));
        let late = after_second(&mut clock, 9, 1, SECOND + 99_999, 4 * SECOND);
        assert_eq!(late.late_us, Some(100_000));
        assert_eq!(clock.local(UTC), Some(UTC - 100_000));
    }

    #[test]
    fn a_move_past_the_guard_waits_for_a_second_packet_that_agrees() {
        let mut clock = Clock::new(28, 0);
        let now = ROUND_US + SECOND;
        sent(&mut clock, 9, Source::Gps, 2, 0, now);
        let far = 30 * SECOND;
        for (from, at) in [(10, now), (10, now + SECOND)] {
            assert_eq!(
                sent(&mut clock, from, Source::Gps, 0, far, at).taken,
                Taken::Held,
                "the same sender in the same round is the same packet again"
            );
        }
        assert_eq!(clock.local(UTC), Some(UTC));
        assert_eq!(
            sent(&mut clock, 12, Source::Gps, 0, far, now + 2 * SECOND).taken,
            Taken::Refined
        );
        assert_eq!(clock.local(UTC), Some(UTC + far));
    }

    #[test]
    fn a_held_packet_stops_waiting_for_agreement() {
        let mut clock = Clock::new(28, 0);
        sent(&mut clock, 9, Source::Gps, 2, 0, SECOND);
        for now in [ROUND_US, ROUND_US + AGREE_US + 1] {
            assert_eq!(
                sent(&mut clock, 10, Source::Gps, 0, 30 * SECOND, now).taken,
                Taken::Held,
                "too late to agree, it is held in turn"
            );
        }
        assert_eq!(clock.local(UTC), Some(UTC));
    }

    #[test]
    fn a_node_whose_rtc_holds_the_time_refuses_a_timebase_beyond_the_bound() {
        let mut clock = Clock::new(1, 0);
        clock.tick(SECOND, Some(UTC));
        assert_eq!(
            sent(&mut clock, 0, Source::Boot(0), 0, 0, 2 * SECOND).taken,
            Taken::Refused,
            "a clock from a boot, though the node has none yet"
        );
        clock.tick(SWEEP_US, Some(UTC + SWEEP_US - SECOND));
        let mine = SECOND - UTC;
        assert_eq!(clock.at(0).unwrap().1.source, Source::Node(1));
        let far = sent(
            &mut clock,
            0,
            Source::Node(0),
            0,
            mine + UTC_BOUND_US + 1,
            SWEEP_US + 1,
        );
        assert_eq!(far.taken, Taken::Refused);
        let near = sent(
            &mut clock,
            0,
            Source::Node(0),
            0,
            mine + UTC_BOUND_US,
            SWEEP_US + 2,
        );
        assert_eq!(
            near.taken,
            Taken::Held,
            "within the bound, it waits for a second"
        );
    }

    #[test]
    fn a_node_with_a_fix_keeps_to_it_until_it_goes_stale() {
        let mut clock = Clock::new(1, 0);
        clock.gps(-UTC, 0);
        clock.tick(0, None);
        assert_eq!(
            clock.at(0),
            Some((
                UTC,
                Timebase {
                    source: Source::Gps,
                    hops: 0
                }
            ))
        );
        assert_eq!(
            sent(&mut clock, 0, Source::Node(0), 0, 0, SECOND).taken,
            Taken::Ignored
        );

        clock.tick(GPS_STALE_US + 1, None);
        assert_eq!(
            clock.at(0).unwrap(),
            (
                UTC,
                Timebase {
                    source: Source::Node(1),
                    hops: 0
                }
            )
        );
        assert_eq!(
            sent(&mut clock, 0, Source::Node(0), 0, -UTC, GPS_STALE_US + 2).taken,
            Taken::Adopted
        );
    }

    #[test]
    fn a_node_takes_back_its_own_clock_as_its_root() {
        let mut clock = Clock::new(24, 0);
        let skew = 3 * SECOND;
        let arrival = sent(&mut clock, 28, Source::Node(24), 1, skew, SECOND);
        assert_eq!(arrival.taken, Taken::Adopted);
        assert_eq!(
            clock.at(0).unwrap().1,
            Timebase {
                source: Source::Node(24),
                hops: 0
            }
        );
        assert_eq!(clock.local(UTC), Some(UTC + skew));
    }

    #[test]
    fn a_root_that_moves_id_keeps_its_clock() {
        let mut clock = Clock::new(24, 0);
        clock.tick(SWEEP_US, Some(UTC));
        clock.renumber(5);
        assert_eq!(
            clock.at(SWEEP_US).unwrap(),
            (
                UTC,
                Timebase {
                    source: Source::Node(5),
                    hops: 0
                }
            )
        );
    }

    #[test]
    fn a_node_that_loses_its_upstream_sweeps_then_becomes_a_root() {
        let mut clock = Clock::new(28, 0);
        sent(&mut clock, 24, Source::Node(24), 0, 0, SECOND);
        clock.tick(SECOND + LOST_US, None);
        assert!(!clock.is_sweeping(SECOND + LOST_US));
        clock.tick(SECOND + LOST_US + 1, None);
        assert!(clock.is_sweeping(SECOND + LOST_US + 1));
        clock.tick(SECOND + LOST_US + 1 + SWEEP_US, None);
        assert_eq!(
            clock.at(0).unwrap().1,
            Timebase {
                source: Source::Node(28),
                hops: 0
            }
        );
    }
}
