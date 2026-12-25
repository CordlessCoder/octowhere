//! Bad data from outside: packets damaged on the air or sent by a faulty member, pairing frames,
//! and stored records damaged or cut short. Whatever comes, a node and its screens must not
//! panic or stop: a panic restarts the board, and what caused it may still be in its flash or in
//! its neighbours' messages when it is back.
//!
//! Every run is seeded and repeats. `OCTOWHERE_BAD_DATA_RUNS` sets how many of them each test
//! makes, and `OCTOWHERE_BAD_DATA_SEED` the first's seed.

mod air;
mod gnss;
mod pairing;
mod random;
mod screens;
mod stored;
