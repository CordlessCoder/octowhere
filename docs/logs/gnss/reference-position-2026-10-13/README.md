# The stored fix on a board, 2026-10-13

1A38 has no sky on the bench, so `bench/reference-position` (`43f0a24`, on `71fe9b2`) feeds the
stored-fix tracker a stand-in once per boot: Quectel's example position, 24.772816 N
121.022636 E at 175 m. Its `reference-position-forget` feature deletes the stored fix at boot.
Every build had `pair-inject`, `fix-inject` and `rtc-inject`. Each log is a capture from the
reset that opening the port gives, which the firmware takes as a power-on, so it sends the
module its references. The RTC had no time, so none was sent.

1. `send.log`, the stand-in alone, after the boot that followed its flash had stored it: the
   stored position went out at 1.71 s, before this boot fed anything, and the module answered
   `PAIR_ACK command=600 status=Accepted` 46 ms later. The stand-in fed at 1.80 s was not
   stored again, being where the stored fix was.
2. `store.log`, both features: the stored fix was forgotten at load, so none was sent at 1.71 s.
   The stand-in was fed at 2.02 s and stored, `Position saved in 84041us`.
3. `cleared.log`, `71fe9b2` after a boot of the forget build: no fix stored, so none sent.

The time to first fix needs the sky, and is not measured here.
