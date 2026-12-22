//! Two pretend games in one shared battle (a **Battle together** or a **VS battle**): the host's
//! game driven by a [`Host`], the guest's by a [`Guest`], and the pretend network between them
//! ([`Net`], which can drop out). The harness tests/together.rs and tests/together_level_sync.rs
//! share; each game is a [`Game`] (pair.rs).

use duo_engine::Engine;
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::level_sync::PlayerCap;

use super::pair::Game;

/// The pieces between the host and the guest, in this process (a test may use the real co-op
/// relay instead).
#[derive(Default)]
pub struct Net {
    /// The guest's connection is down: everything sent either way is lost.
    pub down: bool,
    pub to_guest: usize,
    pub to_host: usize,
}

/// One frame of both games: each relay's request, then the pieces across.
pub fn frame(host: &mut Host<'_>, hg: &mut Game, guest: &mut Guest, gg: &mut Game, net: &mut Net) {
    hg.tick();
    gg.tick();
    if !hg.done()
        && let Some(r) = host.step(&hg.snapshot())
    {
        hg.apply(r);
    }
    for b in host.take_outgoing() {
        net.to_guest += 1;
        if !net.down {
            guest.receive(&b).unwrap();
        }
    }
    if !gg.done()
        && let Some(r) = guest.step(&gg.snapshot())
    {
        gg.apply(r);
    }
    for b in guest.take_outgoing() {
        net.to_host += 1;
        if !net.down {
            host.receive(&b).unwrap();
        }
    }
}

/// The host of a shared battle (seed 11, a double; VS at level 50), the guest's app having said
/// no level cap (as an older one).
pub fn shared<'e>(engine: &'e Engine, data: &'e HostData, battle_type: u32, kind: RemoteKind) -> Host<'e> {
    shared_with_cap(engine, data, battle_type, kind, PlayerCap::default())
}

/// [`shared`], the guest's app having said `guest_cap` (its coop `engine` message, protocol 22).
pub fn shared_with_cap<'e>(
    engine: &'e Engine,
    data: &'e HostData,
    battle_type: u32,
    kind: RemoteKind,
    guest_cap: PlayerCap,
) -> Host<'e> {
    let mask = if kind == RemoteKind::Together { CLIENTS_TOGETHER } else { CLIENTS_TWO };
    let mut setup = HostSetup::new(battle_type, RULE_DOUBLE, mask);
    setup.seed = Some(11);
    let mut h =
        Host::new_remote(engine, data, setup, RemoteSetup { kind, level50: true, guest_cap }).unwrap();
    h.set_take_items(true);
    h
}

/// Runs both games to their ends (or `limit` frames), calling `each` before every frame.
pub fn run(
    host: &mut Host<'_>,
    hg: &mut Game,
    guest: &mut Guest,
    gg: &mut Game,
    mut each: impl FnMut(usize, &mut Host<'_>, &mut Guest, &mut Net),
) -> Net {
    let mut net = Net::default();
    for f in 0..20_000 {
        each(f, host, guest, &mut net);
        frame(host, hg, guest, gg, &mut net);
        if hg.done() && gg.done() {
            return net;
        }
    }
    panic!(
        "the battle never ended\nhost: {}\nguest: {}",
        host.take_log().join("\n"),
        guest.take_log().join("\n")
    );
}

/// The end request a game got: result, flags and its Pokémon's end values.
pub fn end_of(g: &Game) -> (u32, u32, Vec<EndMon>) {
    match g.end.clone() {
        Some(Request::End { result, flags, mons, .. }) => (result, flags, mons),
        other => panic!("no end request: {other:?} (detached {})", g.detached),
    }
}
