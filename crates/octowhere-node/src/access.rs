//! When a node sends, by contention (see "Medium access" in the protocol). What it holds says
//! when its own packet is due. Once due, a packet waits a random backoff of whole [`STEP_US`]
//! and goes if the channel is clear then, or backs off again.

use octowhere_mesh::packet::MAX_PACKET;
use octowhere_mesh::schedule::{FLOOR_US, REST_TIMES, airtime_us};

/// One step of a backoff: long enough for a node to detect another's preamble and for its own
/// transmission to start, so that two nodes a step apart do not both send.
pub const STEP_US: i64 = 10_000;
/// A packet once due waits up to this many steps, so that the nodes that heard one packet do not
/// all answer it at once.
pub const STEPS: u32 = 32;
/// A node that found the channel busy waits up to this many steps, past the longest packet.
pub const BUSY_STEPS: u32 = 64;
/// A node's floor and its news come up to this much early, drawn at each of its packets, so that
/// nodes that started together drift apart rather than contend at every floor.
pub const SPREAD_US: i64 = 10_000_000;
/// How long after a node's last packet its news may go, less the spread drawn for it.
pub const NEWS_US: i64 = 20_000_000;
/// News found already due waits up to this long, drawn once. A node looks for news when it hears
/// a packet or a round ends, which many nodes do at once, and the backoff alone is too short to
/// keep them all apart. It looks this often too once news may go, since its own move wakes it for
/// nothing else.
pub const NEWS_SPREAD_US: i64 = 10_000_000;
/// A summary or a request, which asks for what a node lacks, waits up to this long once due,
/// drawn once. Nodes that cannot hear each other often answer one packet together, and the
/// backoff keeps a node apart only from those it hears.
pub const REPAIR_SPREAD_US: i64 = 5_000_000;
/// The airtime band O allows a node in an hour: its 10% duty cycle, which EN 300 220-2 V3.3.1
/// (clause 4.4.3) measures over an hour there.
pub const HOUR_AIRTIME_US: i64 = 360_000_000;
/// The ledger sums a node's airtime in slices this long.
const SLICE_US: i64 = 300_000_000;
/// The slices the ledger keeps: a time's own and the twelve before it, which hold the hour
/// before it and up to a slice more.
const SLICES: i64 = 13;

/// What a node holds to send, which says when its own packet is due.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holding {
    /// Records or messages, which go at once.
    pub records: bool,
    /// A summary or a request, which go at the time drawn for them.
    pub repair: bool,
    /// Positions or a word worth sending before the floor, which wait [`NEWS_US`] after the last
    /// packet, or a time drawn for them where that has passed.
    pub news: bool,
}

/// What a node has sent, on its local timer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Access {
    /// When its last own packet started, and the spread drawn for it.
    own: Option<(i64, i64)>,
    /// Until when it stays silent: after its last transmission, or a channel found busy.
    quiet_until: i64,
    /// When the repair it holds is due, once drawn.
    repair_at: Option<i64>,
    /// When the news it holds is due, once drawn.
    news_at: Option<i64>,
    ledger: Ledger,
}

/// The airtime a node sent in each of the last [`SLICES`] slices of its local timer.
#[derive(Clone, Copy, Debug, Default)]
struct Ledger {
    /// Slice `k`'s airtime at `k % SLICES`.
    sums: [i64; SLICES as usize],
    /// The newest slice written.
    newest: i64,
}

impl Ledger {
    fn at(slice: i64) -> usize {
        slice.rem_euclid(SLICES) as usize
    }

    fn add(&mut self, at: i64, airtime: i64) {
        let slice = at.div_euclid(SLICE_US);
        for stale in (self.newest + 1).max(slice - SLICES + 1)..=slice {
            self.sums[Self::at(stale)] = 0;
        }
        self.newest = self.newest.max(slice);
        self.sums[Self::at(slice)] += airtime;
    }

    /// The earliest local time from `now` at which `airtime` more keeps every hour's airtime
    /// within [`HOUR_AIRTIME_US`].
    fn allows(&self, now: i64, airtime: i64) -> i64 {
        let slice = now.div_euclid(SLICE_US).max(self.newest);
        let mut oldest = (slice - SLICES + 1).max(self.newest - SLICES + 1);
        let mut held: i64 = (oldest..=self.newest).map(|k| self.sums[Self::at(k)]).sum();
        let first = oldest;
        while held + airtime > HOUR_AIRTIME_US && oldest <= self.newest {
            held -= self.sums[Self::at(oldest)];
            oldest += 1;
        }
        match oldest == first {
            true => now,
            // Slice `oldest - 1` leaves the ledger's hour once a slice is `SLICES` past it.
            false => now.max((oldest - 1 + SLICES) * SLICE_US),
        }
    }
}

impl Access {
    /// When the node's own packet is due at local time `now`, holding `holding`: its first at
    /// once. `draw` gives a random time below its bound, taken where a repair is new or news is
    /// found already due.
    pub fn own_due(&mut self, holding: Holding, now: i64, mut draw: impl FnMut(i64) -> i64) -> i64 {
        let repair = match holding.repair {
            true => Some(
                *self
                    .repair_at
                    .get_or_insert_with(|| now + draw(REPAIR_SPREAD_US)),
            ),
            false => {
                self.repair_at = None;
                None
            }
        };
        if !holding.news {
            self.news_at = None;
        } else if let (Some((at, spread)), None) = (self.own, self.news_at) {
            let due = at - spread + NEWS_US;
            self.news_at = Some(if due > now {
                due
            } else {
                now + draw(NEWS_SPREAD_US)
            });
        }
        let due = match self.own {
            None => now,
            Some(_) if holding.records => now,
            Some((at, spread)) => {
                let floor = at - spread + FLOOR_US;
                self.news_at.map_or(floor, |news| news.min(floor))
            }
        };
        self.after_quiet(repair.map_or(due, |repair| repair.min(due)))
    }

    /// When to look for news again at local time `now`, with none held: when it may next go, and
    /// then every [`NEWS_SPREAD_US`].
    #[must_use]
    pub fn look_for_news(&self, now: i64) -> Option<i64> {
        let (at, spread) = self.own?;
        let from = at - spread + NEWS_US;
        Some(if from > now {
            from
        } else {
            now + NEWS_SPREAD_US
        })
    }

    /// When a transmission due at local time `at` may go: after the rest, and once the hour
    /// has room for the longest packet.
    #[must_use]
    pub fn after_quiet(&self, at: i64) -> i64 {
        let at = at.max(self.quiet_until);
        self.ledger.allows(at, airtime_us(MAX_PACKET))
    }

    /// Notes a transmission of `len` bytes that started at local time `at`: the node's own
    /// packet, with `spread` below [`SPREAD_US`] drawn for it, when `own` holds one. The node
    /// rests [`REST_TIMES`] airtimes after it.
    pub fn sent(&mut self, at: i64, len: usize, own: Option<i64>) {
        self.note(at, len, own, REST_TIMES);
    }

    /// Notes the node's own packet as [`Access::sent`] does, one that carried its own key
    /// messages, after which it does not rest: the switch waits on every key message leaving
    /// the remover, and [`HOUR_AIRTIME_US`] bounds the airtime it spends.
    pub fn sent_keys(&mut self, at: i64, len: usize, spread: i64) {
        self.note(at, len, Some(spread), 0);
    }

    fn note(&mut self, at: i64, len: usize, own: Option<i64>, rest: i64) {
        if let Some(spread) = own {
            self.own = Some((at, spread));
            self.repair_at = None;
            self.news_at = None;
        }
        self.quiet_until = at + (1 + rest) * airtime_us(len);
        self.ledger.add(at, airtime_us(len));
    }

    /// Notes the channel found busy at local time `now`, with a backoff of `wait` from there.
    pub fn busy(&mut self, now: i64, wait: i64) {
        self.quiet_until = self.quiet_until.max(now + wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000 * 1_000_000;

    #[test]
    fn the_first_packet_and_records_go_at_once() {
        let mut access = Access::default();
        assert_eq!(access.own_due(Holding::default(), NOW, |_| 0), NOW);
        access.sent(NOW, 40, Some(0));
        let later = NOW + 10 * 1_000_000;
        let records = Holding {
            records: true,
            ..Holding::default()
        };
        assert_eq!(access.own_due(records, later, |_| 0), later);
    }

    #[test]
    fn news_waits_its_time_and_the_floor_comes_without_it() {
        let mut access = Access::default();
        access.sent(NOW, 40, Some(0));
        let news = Holding {
            news: true,
            ..Holding::default()
        };
        assert_eq!(access.own_due(news, NOW + 1, |_| 0), NOW + NEWS_US);
        assert_eq!(
            access.own_due(Holding::default(), NOW + 1, |_| 0),
            NOW + FLOOR_US
        );
    }

    #[test]
    fn news_found_overdue_waits_the_time_drawn_for_it_once() {
        let mut access = Access::default();
        access.sent(NOW, 40, Some(0));
        let news = Holding {
            news: true,
            ..Holding::default()
        };
        let late = NOW + NEWS_US + 5_000_000;
        assert_eq!(access.own_due(news, late, |_| 4_000_000), late + 4_000_000);
        assert_eq!(
            access.own_due(news, late + 1, |_| 0),
            late + 4_000_000,
            "drawn once"
        );
        assert_eq!(
            access.own_due(Holding::default(), late + 2, |_| 0),
            NOW + FLOOR_US,
            "another node's packet carried it"
        );
        let near = NOW + FLOOR_US - 1_000_000;
        assert_eq!(
            access.own_due(news, near, |_| 4_000_000),
            NOW + FLOOR_US,
            "the floor does not wait for it"
        );
    }

    #[test]
    fn a_node_looks_for_news_when_it_may_go_and_then_now_and_again() {
        let mut access = Access::default();
        assert_eq!(access.look_for_news(NOW), None);
        access.sent(NOW, 40, Some(3_000_000));
        let from = NOW + NEWS_US - 3_000_000;
        assert_eq!(access.look_for_news(NOW + 1), Some(from));
        assert_eq!(access.look_for_news(from), Some(from + NEWS_SPREAD_US));
    }

    #[test]
    fn a_repair_waits_the_time_drawn_for_it_once() {
        let mut access = Access::default();
        access.sent(NOW, 40, Some(0));
        let repair = Holding {
            repair: true,
            ..Holding::default()
        };
        assert_eq!(
            access.own_due(repair, NOW + 1, |_| 3_000_000),
            NOW + 3_000_001
        );
        assert_eq!(
            access.own_due(repair, NOW + 2, |_| 0),
            NOW + 3_000_001,
            "drawn once"
        );
        access.sent(NOW + 3_000_001, 40, Some(0));
        assert_eq!(
            access.own_due(repair, NOW + 4_000_000, |_| 0),
            NOW + 4_000_000
        );
    }

    #[test]
    fn a_spread_brings_the_floor_early() {
        let mut access = Access::default();
        access.sent(NOW, 40, Some(3_000_000));
        let floor = access.own_due(Holding::default(), NOW + 1, |_| 0);
        assert_eq!(floor, NOW + FLOOR_US - 3_000_000);
    }

    #[test]
    fn a_node_rests_nine_airtimes_after_sending() {
        let mut access = Access::default();
        access.sent(NOW, 255, None);
        let records = Holding {
            records: true,
            ..Holding::default()
        };
        let quiet = NOW + 10 * airtime_us(255);
        assert_eq!(access.own_due(records, NOW + 1, |_| 0), quiet);
        assert_eq!(access.own_due(Holding::default(), NOW + 1, |_| 0), quiet);
        access.busy(NOW + 1, 1);
        assert_eq!(
            access.after_quiet(NOW),
            quiet,
            "a busy channel keeps the rest"
        );
        access.busy(quiet, 30_000);
        assert_eq!(access.after_quiet(NOW), quiet + 30_000);
    }

    #[test]
    fn a_node_does_not_rest_after_its_own_key_messages() {
        let mut access = Access::default();
        access.sent_keys(NOW, 255, 0);
        let records = Holding {
            records: true,
            ..Holding::default()
        };
        assert_eq!(
            access.own_due(records, NOW + 1, |_| 0),
            NOW + airtime_us(255)
        );
    }

    #[test]
    fn the_hour_holds_a_node_to_its_airtime() {
        let mut access = Access::default();
        let longest = airtime_us(MAX_PACKET);
        let mut at = NOW;
        while access.after_quiet(at) == at {
            access.sent_keys(at, MAX_PACKET, 0);
            at += longest;
        }
        let sent = (at - NOW) / longest;
        assert_eq!(sent, HOUR_AIRTIME_US / longest, "packets in the hour");
        let open = access.after_quiet(at);
        assert!(open >= NOW + 3_600_000_000, "not before an hour has passed");
        assert!(
            open <= (NOW / SLICE_US + 1) * SLICE_US + 3_600_000_000,
            "nor more than a slice after"
        );
    }
}
