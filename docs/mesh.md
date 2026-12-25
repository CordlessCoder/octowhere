# The mesh

How octowhere's devices share positions and messages over LoRa. This is an explanation. The
[protocol's design document](../context/LORA-PROTOCOL.md) is the authority: it has every field and
rule, and the reason for each.

![Four screens: a pairing's code, the inbox, a request to remove a member, and a crowded member face](images/mesh-screens.png)

You can watch it work in the [browser simulator](https://cordlesscoder.github.io/octowhere/#relay),
where three devices run the real code and a message goes past its sender's range.

- [What it has to do](#what-it-has-to-do)
- [Sharing what you know](#sharing-what-you-know)
- [Sharing the channel](#sharing-the-channel)
- [Packets](#packets)
- [Messages](#messages)
- [Agreeing on the time](#agreeing-on-the-time)
- [Security](#security)
- [Pairing](#pairing)
- [Removing a member](#removing-a-member)
- [What it costs](#what-it-costs)

## What it has to do

A closed group of up to 32 equal devices shares positions and messages. There is no gateway and no
coordinator, and nobody plans who hears whom. People walk out of range and back, devices restart,
and some have no GNSS fix. LoRa trades speed for range: at our settings a full packet takes 0.4 s
to send, and the rules of the band allow each device to transmit 10% of the time.

| Setting | Value |
| --- | --- |
| Frequency | 869.480 MHz, in the band 869.40 to 869.65 MHz |
| Modulation | LoRa, spreading factor 7, 125 kHz, coding rate 4/5 |
| Power | +17 dBm at the radio, about 16 dBm e.r.p. from the antenna's data sheet, where the band allows 27 |
| Duty cycle | Under 10% |

Spreading factor 7 is provisional. Factor 8 should reach further and takes 1.77 times as long to
send, and the choice waits for a range test.

## Sharing what you know

A routed mesh finds paths and forwards packets along them, and must repair the paths whenever
someone moves. Octowhere has no routes. Each device keeps a table of everyone's latest position,
and broadcasts the entries that are news.

```mermaid
sequenceDiagram
    participant A
    participant B
    participant C
    Note over A,C: A and C cannot hear each other
    A->>B: A is here, 12:00:05
    Note over B: Newer than what I held
    B->>A: A is here, 12:00:05. B is there, 12:00:20
    B->>C: (the same packet)
    Note over C: Now knows where A is
```

Every entry carries the UTC second it was observed, set once by its owner. Whoever hears two keeps
the newer. That is the whole merge rule. It works in any order, over any number of hops, and a
relay adds no error. It also makes recorded packets harmless to replay: an old position arrives
with its old time, and loses.

A device sends its own position again after it has moved about 25 m. It relays news of others the
same way, in its next packet.

## Sharing the channel

Devices contend for the channel: they listen, and send when it is quiet.

| A device holds | It sends |
| --- | --- |
| A message, or a change to the group | At once |
| A question about something it lacks | At a random time within 5 s |
| News of positions | 10 to 20 s after its last packet, or within 10 s where that has passed |
| Nothing new | 120 to 130 s after its last packet, so that others know it is there |

Before each packet it waits a random time of up to 0.31 s, in steps of 10 ms, still listening. A
step is long enough to detect someone else starting. If the radio detects a packet at the end of
the wait, the device waits again.

**Not saying what has been said.** While a device waits, it may hear another send the same news. If
that sender also reports hearing every neighbour this device has, there is nobody left to tell, and
the device drops what was covered. Without this, one message to 32 people in one place would be
sent 32 times. With it, once.

**The road not taken.** The first design gave each device a fixed slot in a 45 s round, timed by
GPS. It was built, and it ran on two boards. A message waited about half a round at every hop, and
the timing took a great deal of code. Contention replaced it, at the price of leaving the receiver
on all the time. The slots are kept on the `tdma` branch, and the [power
investigation](../context/POWER-INVESTIGATION.md) has the case for each.

## Packets

```text
+------------------+--------------------------------------------------------+
| synthetic IV, 16 | encrypted: header, 7 | record | record | record | ... |
+------------------+--------------------------------------------------------+
```

A packet is at most 255 bytes. All of it is encrypted, the sender's id included, so a listener
without the key cannot tell which device sent it.

The encryption is AES-SIV. Its 16-byte synthetic IV is computed from the key and the contents, and
serves as nonce and authentication tag in one. ChaCha20-Poly1305 with a random nonce would have
taken 12 bytes more, about 18 ms on the air in every packet. SIV's one weakness is that two
identical packets look identical, and the time in each header prevents that.

The header names the sender, the clock it goes by and the second the packet starts. After it come
typed records:

| Record | Carries |
| --- | --- |
| Positions | 73 bits each: id, latitude and longitude to about 1 m, age and quality. Up to 23 fit |
| Neighbours | Who the sender hears, as a 32-bit set |
| Digests | A 32-bit hash of the member table, and one of the messages held |
| Member, gone | A member's keys and name, or the word that one left, signed |
| Message | See below |
| Request, summary | What the sender lacks, or holds, so that others can fill the gaps |

A device skips record types it does not know, so new ones can be added without breaking older
firmware. A change to the header does break it, and the header's version number says so.

**Digests instead of repetition.** Members' records and messages change rarely, so sending them
regularly would waste most of the channel. Each packet carries only a hash of what its sender
holds. Two devices whose hashes keep differing ask each other for what is missing.

## Messages

A message is flooded: each device passes it on once, unless everyone near it already has it. Every
device then keeps it for 24 hours, private ones included, and gives it to any neighbour that turns
out to lack it. So a message reaches someone who was out of range when it was sent, as soon as they
meet anyone who holds it.

A message to one member is sealed again under a key only those two share. The devices between carry
it without being able to read it, though they can see who it is from and to. Its recipient
acknowledges it, and the screen says *delivered* only once that arrives.

A call for help is a message to the whole group that every member's device acknowledges, so the
caller sees whose device has it. It stays open until the caller says that help is over.

## Agreeing on the time

Positions, messages and key changes are all stamped with the time, to the second. A device with a
fix has it from GPS. One without takes it from the packets it hears.

Each header says where its sender's clock came from, and how many hops away. GPS beats a
battery-backed clock, which beats a clock started at power-on. A device follows the best clock it
hears, and corrects itself only from devices closer to that clock's source, so no two can chase
each other.

A recorded packet played back later would carry the wrong time, so a device whose own clock holds
the time refuses any that is more than 5 minutes from it, and a large correction needs a second
packet that agrees.

## Security

The protocol assumes that anyone can listen, record, replay and transmit, and that a device can be
lost.

| Threat | Answer |
| --- | --- |
| Someone listening | Every packet is encrypted under the group's key |
| Following a device by its id | No id is sent in the clear. A transmission can still be located by its signal |
| Replaying a position or message | Each carries its own time, and loses to anything newer or is recognised |
| A member reading others' private messages | Each pair of members has its own key, from X25519 |
| A member replacing another's identity | Member records are signed with that member's Ed25519 key |
| A lost or stolen device | The rest of the group moves to a new key |
| Someone in the middle of a pairing | Both screens show a code, which they get one chance in a million to match |

What it does not do:

- **A member can lie about positions.** The group's key proves that a sender is a member, not which
  one, and positions are not signed.
- **It cannot resist jamming.**
- **Keys are stored in flash unencrypted.** Anyone who takes a device apart can read them.
- **It has not been audited** by anyone outside the project. Our own review found seven defects,
  fixed since, and the attacks it left open are [staged as simulator
  tests](../crates/octowhere-sim/tests/security.rs). What remains is under
  ["Open"](../context/LORA-PROTOCOL.md#open) in the design.

## Pairing

```mermaid
sequenceDiagram
    participant N as New device
    participant M as Member
    N->>M: Public key (every 2 s)
    M->>N: Public key, and a commitment to a nonce
    N->>M: Nonce
    M->>N: The nonce committed to
    Note over N,M: Both screens show a six-digit code.<br/>Both people confirm that it matches.
    N->>M: Accept, and its name (sealed)
    M->>N: Group key, id and member list (sealed, in parts)
    N->>M: Stored, and its signed record
    M->>N: Done
```

The commitment is what makes six digits enough. The member fixes its nonce before it sees the
other's, so someone in the middle cannot search offline for keys that make the two codes agree.
They get one guess, and a wrong one shows as two different codes.

A device listens for pairing only while its user has asked it to. The exchange has a channel of its
own, at 869.850 MHz and +2 dBm. The new device stores the group before the member stores it, so
losing the last packets cannot leave a member in the table that never joined.

## Removing a member

A key cannot be taken back from a lost device, so the others leave it behind.

1. One member makes a new key and sends it to every remaining member, sealed for each and signed.
2. The key names a moment, a few minutes ahead, when everyone switches. Until then each screen
   shows who asked to remove whom, and its user can decline.
3. At that moment the group moves to the new key. The removed device can no longer read it, and is
   told.

The hard part is a group that is not all in one place.

- **Someone was away.** The others keep the old key until everyone has moved, up to the last four
  keys. When they hear that member under an old one, they send the next.
- **Two people removed at once**, in parts of the group that could not hear each other. Both keys
  are valid, so every device applies the same rule, the lower id of the two removers wins, and the
  parts settle on one key once they meet. The simulator stages this with the parts apart through
  one switch and through two.
- **Someone changed their mind.** A removal can be declined for a day after it took effect, and the
  device goes back.

## What it costs

From the simulator, with every device holding a fix and sending what the firmware sends:

| Group of 32 | Channel in use | Receptions lost to collisions |
| --- | --- | --- |
| All in reach, standing still | 2% | 0.3% |
| All in reach, each moving 44 m every 30 s | 10% | 0.9% |

- A message reaches 31 devices in reach in 0.2 to 0.5 s, in a single packet.
- Along a line of twelve, each hearing only the next, it takes 3.4 to 4.3 s end to end.
- In scattered groups of 32 on the move, the positions a device holds of the others are 30 s old at
  the median and 69 s at the 95th percentile. The busiest device transmits 1.9% of the time.

These are simulated. The simulator models collisions, capture and lossy links, not terrain or
interference. [Verification](verification.md) says what has been run on boards.
