//! Where the mixer's inserts send their signal: into another insert (a group) or the master, extra
//! copies through sends, and keys for effects that listen to another insert (sidechain).
//!
//! The rules live here, for the live engine, exports, stems and the commands alike. Nothing may
//! end up feeding itself, neither through outputs and sends nor through a sidechain.

use crate::model::{EffectSlot, FX_SLOTS, InsertSend, MIXER_INSERTS, MixerInsert, Project};

/// An insert's output that leads nowhere. Only stems use it, for tracks that are needed as a
/// sidechain key but must not be heard. It is never saved.
pub const NO_OUTPUT: u32 = u32::MAX;

/// The loudest a send can be.
pub const MAX_SEND: f32 = 1.5;

const N: usize = MIXER_INSERTS;
/// A set of inserts, one bit each.
type Set = u16;

/// Effects that can listen to another insert.
pub fn takes_sidechain(plugin_id: &str) -> bool {
    plugin_id == "org.depeche.fx.compressor"
}

fn members(set: Set) -> impl Iterator<Item = usize> {
    (0..N).filter(move |b| set & (1 << b) != 0)
}

/// A 1-based insert number as an index.
fn index(insert: u32) -> Option<usize> {
    (insert as usize).checked_sub(1).filter(|b| *b < N)
}

fn keyed(slots: &[Option<EffectSlot>]) -> impl Iterator<Item = (usize, u32)> + '_ {
    let slots = slots.iter().enumerate().take(FX_SLOTS);
    slots.filter_map(|(s, fx)| fx.as_ref().filter(|fx| takes_sidechain(&fx.plugin_id)).and_then(|fx| Some((s, fx.sidechain?))))
}

/// Which insert has to be finished before which.
#[derive(Default)]
struct Graph {
    next: [Set; N],
}

impl Graph {
    /// Everything `from` ends up in, itself included.
    fn reach(&self, from: usize) -> Set {
        let mut seen: Set = 1 << from;
        loop {
            let more = members(seen).fold(seen, |s, b| s | self.next[b]);
            if more == seen {
                return seen;
            }
            seen = more;
        }
    }

    /// The one check for cycles: adds a connection, or returns false if it would close a loop.
    fn connect(&mut self, from: usize, to: usize) -> bool {
        if self.reach(to) & (1 << from) != 0 {
            return false;
        }
        self.next[from] |= 1 << to;
        true
    }
}

/// Says what is wrong with the mixer's connections, if anything.
pub fn check(project: &Project) -> Result<(), String> {
    let mut graph = Graph::default();
    let mut connect = |from: usize, to: u32, how: &str| {
        let to = index(to).ok_or("There is no such mixer track")?;
        if graph.connect(from, to) {
            return Ok(());
        }
        Err(if from == to {
            format!("Mixer track {} can't {how} itself", from + 1)
        } else {
            format!("Mixer track {} can't {how} track {}: the signal would go round in a circle", from + 1, to + 1)
        })
    };
    for (b, ins) in project.mixer.iter().enumerate().take(N) {
        if let Some(out) = ins.output {
            connect(b, out, "go into")?;
        }
        for send in &ins.sends {
            connect(b, send.target, "send to")?;
        }
    }
    for (b, ins) in project.mixer.iter().enumerate().take(N) {
        for (_, source) in keyed(&ins.effects) {
            let source = index(source).ok_or("There is no such mixer track")?;
            connect(source, b as u32 + 1, "be the sidechain of")?;
        }
    }
    match keyed(&project.master_effects).any(|(_, source)| index(source).is_none()) {
        true => Err("There is no such mixer track".into()),
        false => Ok(()),
    }
}

/// Takes out connections that can't work, as a hand-edited file might have.
pub(crate) fn sanitize(mixer: &mut [MixerInsert], master_effects: &mut [Option<EffectSlot>]) {
    let mut graph = Graph::default();
    for (b, ins) in mixer.iter_mut().enumerate().take(N) {
        ins.output = ins.output.filter(|t| index(*t).is_some_and(|t| graph.connect(b, t)));
        let mut seen: Set = 0;
        ins.sends.retain_mut(|send| {
            send.level = if send.level.is_finite() { send.level.clamp(0.0, MAX_SEND) } else { 0.0 };
            let Some(t) = index(send.target).filter(|t| seen & (1 << t) == 0) else { return false };
            seen |= 1 << t;
            graph.connect(b, t)
        });
    }
    for (b, ins) in mixer.iter_mut().enumerate().take(N) {
        for fx in ins.effects.iter_mut().flatten() {
            let ok = |s: &u32| takes_sidechain(&fx.plugin_id) && index(*s).is_some_and(|s| graph.connect(s, b));
            fx.sidechain = fx.sidechain.filter(ok);
        }
    }
    for fx in master_effects.iter_mut().flatten() {
        fx.sidechain = fx.sidechain.filter(|s| takes_sidechain(&fx.plugin_id) && index(*s).is_some());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Output {
    Master,
    Insert(usize),
    Nowhere,
}

/// The mixer's connections, worked out ahead of time so the audio thread only has to read them.
#[derive(Debug, Clone, PartialEq)]
pub struct Routing {
    /// The inserts so that each comes after everything it needs. With no connections, 0, 1, 2…
    pub(crate) order: [usize; N],
    pub(crate) output: [Output; N],
    /// Inserts each one sends to, and how loud.
    pub(crate) sends: [Set; N],
    pub(crate) levels: [[f32; N]; N],
    /// The insert each effect listens to; the master's effects come first.
    pub(crate) keys: [[Option<usize>; FX_SLOTS]; N + 1],
    /// Where the signal of each insert gets to through outputs and sends, itself included.
    down: [Set; N],
    /// The same the other way round.
    up: [Set; N],
    key_sources: Set,
}

impl Default for Routing {
    /// Every insert goes straight to the master.
    fn default() -> Self {
        Self::of(&[], &[])
    }
}

impl Routing {
    pub fn new(project: &Project) -> Self {
        Self::of(&project.mixer, &project.master_effects)
    }

    fn of(mixer: &[MixerInsert], master_effects: &[Option<EffectSlot>]) -> Self {
        let mut signal = Graph::default();
        let mut output = [Output::Master; N];
        let mut sends = [0; N];
        let mut levels = [[0.0; N]; N];
        let mut keys = [[None; FX_SLOTS]; N + 1];
        for (b, ins) in mixer.iter().enumerate().take(N) {
            if ins.output == Some(NO_OUTPUT) {
                output[b] = Output::Nowhere;
            } else if let Some(t) = ins.output.and_then(index).filter(|t| signal.connect(b, *t)) {
                output[b] = Output::Insert(t);
            }
            for send in &ins.sends {
                if let Some(t) = index(send.target).filter(|t| signal.connect(b, *t)) {
                    sends[b] |= 1 << t;
                    levels[b][t] = send.level.clamp(0.0, MAX_SEND);
                }
            }
        }
        let down: [Set; N] = std::array::from_fn(|b| signal.reach(b));
        let up = std::array::from_fn(|b| (0..N).filter(|u| down[*u] & (1 << b) != 0).fold(0, |s, u| s | 1 << u));

        let mut all = signal;
        let mut key_sources = 0;
        for (s, source) in keyed(master_effects) {
            keys[0][s] = index(source);
        }
        for (b, ins) in mixer.iter().enumerate().take(N) {
            for (s, source) in keyed(&ins.effects) {
                keys[b + 1][s] = index(source).filter(|k| all.connect(*k, b));
            }
        }
        for source in keys.iter().flatten().flatten() {
            key_sources |= 1 << source;
        }

        // The lowest insert that waits for nobody goes next, so that unconnected ones stay in order.
        let mut order = [0; N];
        let mut left: Set = !0;
        for place in &mut order {
            let waiting = members(left).fold(0, |s, b| s | all.next[b]);
            let next = members(left & !waiting).next().unwrap_or(0);
            *place = next;
            left &= !(1 << next);
        }
        Self { order, output, sends, levels, keys, down, up, key_sources }
    }

    /// Everything an insert feeds, through its output and its sends.
    pub(crate) fn targets(&self, from: usize) -> impl Iterator<Item = usize> {
        let out = if let Output::Insert(t) = self.output[from] { 1 << t } else { 0 };
        members(self.sends[from] | out)
    }
}

/// What mute and solo let through.
///
/// A solo is heard all the way to the master, through whatever groups and sends it uses, and a
/// soloed group is heard with everything that feeds it. Effects keep hearing their sidechain
/// whatever is muted or soloed.
pub(crate) struct Flow {
    solo: bool,
    muted: Set,
    /// Soloed inserts and all they feed.
    onward: Set,
    /// Soloed inserts and all that feeds them.
    toward: Set,
    /// Sidechain sources and all that feeds them.
    keyward: Set,
    key_sources: Set,
}

impl Flow {
    pub(crate) fn new(routing: &Routing, muted: impl Fn(usize) -> bool, solo: impl Fn(usize) -> bool) -> Self {
        let set = |f: &dyn Fn(usize) -> bool| (0..N).filter(|b| f(*b)).fold(0, |s: Set, b| s | 1 << b);
        let spread = |set: Set, by: &[Set; N]| members(set).fold(0, |s, b| s | by[b]);
        let solos = set(&solo);
        Self {
            solo: solos != 0,
            muted: set(&muted) & !solos,
            onward: spread(solos, &routing.down),
            toward: spread(solos, &routing.up),
            keyward: spread(routing.key_sources, &routing.up),
            key_sources: routing.key_sources,
        }
    }

    /// Whether what `from` puts out gets into `to`, or with `None` into the master.
    pub(crate) fn passes(&self, from: usize, to: Option<usize>) -> bool {
        let has = |set: Set, b: usize| set & (1 << b) != 0;
        if has(self.muted, from) {
            return false;
        }
        if !self.solo || has(self.onward, from) {
            return true;
        }
        to.is_some_and(|to| has(self.toward, to) || (has(self.keyward, to) && !has(self.onward, to)))
    }

    /// Something uses this insert's signal, so it has to be worked out.
    pub(crate) fn needs(&self, routing: &Routing, b: usize) -> bool {
        self.key_sources & (1 << b) != 0 || self.is_open(routing, b)
    }

    /// Its signal goes somewhere through its output or a send.
    pub(crate) fn is_open(&self, routing: &Routing, b: usize) -> bool {
        (routing.output[b] == Output::Master && self.passes(b, None)) || routing.targets(b).any(|t| self.passes(b, Some(t)))
    }
}

/// What a stem needs besides its own instruments.
pub(crate) struct Reach {
    /// Inserts the stem's sound goes through.
    pub heard: Vec<usize>,
    /// Inserts that only serve as a key for effects on the way, with everything that feeds them.
    pub keys: Vec<usize>,
}

pub(crate) fn flow_of(project: &Project, routing: &Routing) -> Flow {
    let ins = |b: usize| project.mixer.get(b);
    Flow::new(routing, |b| ins(b).is_some_and(|m| m.muted), |b| ins(b).is_some_and(|m| m.solo))
}

/// Which inserts can be heard at the master, given mutes, solos and closed sends.
pub(crate) fn heard(project: &Project) -> [bool; N] {
    let routing = Routing::new(project);
    let flow = flow_of(project, &routing);
    let mut out = [false; N];
    for &b in routing.order.iter().rev() {
        out[b] = match routing.output[b] {
            Output::Master => flow.passes(b, None),
            Output::Insert(t) => flow.passes(b, Some(t)) && out[t],
            Output::Nowhere => false,
        } || members(routing.sends[b]).any(|t| routing.levels[b][t] > 0.0 && flow.passes(b, Some(t)) && out[t]);
    }
    out
}

pub(crate) fn reach(project: &Project, insert: usize) -> Reach {
    let routing = Routing::new(project);
    let heard = routing.down[insert];
    let mut keys: Set = 0;
    let mut look: Set = heard;
    // A key's own effects can have keys, too.
    while look != 0 {
        let sources = members(look).flat_map(|b| routing.keys[b + 1].iter().flatten());
        let found = sources.fold(0, |s: Set, k| s | routing.up[*k]) & !heard & !keys;
        keys |= found;
        look = found;
    }
    Reach { heard: members(heard).collect(), keys: members(keys).collect() }
}

/// Leaves a key-only insert connected to other key-only inserts and nothing else.
pub(crate) fn keep_for_keys(ins: &mut MixerInsert, keys: &[usize]) {
    let wanted = |t: u32| index(t).is_some_and(|t| keys.contains(&t));
    ins.output = Some(ins.output.filter(|t| wanted(*t)).unwrap_or(NO_OUTPUT));
    ins.sends.retain(|s: &InsertSend| wanted(s.target));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressor(sidechain: Option<u32>) -> Option<EffectSlot> {
        Some(EffectSlot {
            plugin_id: "org.depeche.fx.compressor".into(),
            name: "Compressor".into(),
            enabled: true,
            param_values: vec![],
            plugin_path: None,
            mix: 1.0,
            sidechain,
        })
    }

    fn project() -> Project {
        let mut p = Project::blank();
        p.normalize();
        p
    }

    fn send(target: u32) -> InsertSend {
        InsertSend { target, level: 0.5 }
    }

    #[test]
    fn a_cycle_is_rejected_however_it_is_made() {
        let mut p = project();
        p.mixer[0].output = Some(2);
        p.mixer[1].output = Some(3);
        assert_eq!(check(&p), Ok(()));

        let mut outputs = p.clone();
        outputs.mixer[2].output = Some(1);
        assert!(check(&outputs).unwrap_err().contains("circle"));

        let mut sends = p.clone();
        sends.mixer[2].sends = vec![send(1)];
        assert!(check(&sends).is_err());

        // Track 1 would wait for track 3, which waits for track 1.
        let mut key = p.clone();
        key.mixer[0].effects[0] = compressor(Some(3));
        assert!(check(&key).is_err());

        let mut own = p.clone();
        own.mixer[4].output = Some(5);
        assert!(check(&own).unwrap_err().contains("itself"));

        let mut missing = p;
        missing.mixer[4].output = Some(17);
        assert!(check(&missing).is_err());
    }

    #[test]
    fn a_broken_file_loses_only_the_connections_that_cant_work() {
        let mut p = project();
        p.mixer[0].output = Some(2);
        p.mixer[1].output = Some(1);
        p.mixer[2].sends = vec![send(4), send(4), send(0), InsertSend { target: 5, level: 9.0 }];
        p.mixer[3].effects[0] = compressor(Some(40));
        p.normalize();
        assert_eq!((p.mixer[0].output, p.mixer[1].output), (Some(2), None));
        assert_eq!(p.mixer[2].sends, vec![send(4), InsertSend { target: 5, level: MAX_SEND }]);
        assert_eq!(p.mixer[3].effects[0].as_ref().unwrap().sidechain, None);
        assert_eq!(check(&p), Ok(()));
    }

    #[test]
    fn inserts_come_after_what_they_need_and_otherwise_keep_their_order() {
        assert_eq!(Routing::default().order, std::array::from_fn(|b| b));
        let mut p = project();
        p.mixer[4].output = Some(1);
        p.mixer[1].effects[0] = compressor(Some(8));
        let order = Routing::new(&p).order;
        let at = |b: usize| order.iter().position(|x| *x == b).unwrap();
        assert!(at(4) < at(0) && at(7) < at(1), "{order:?}");
    }

    #[test]
    fn solo_follows_the_signal_both_ways() {
        // 1 and 2 go into group 3; 1 also sends to 4.
        let mut p = project();
        p.mixer[0].output = Some(3);
        p.mixer[1].output = Some(3);
        p.mixer[0].sends = vec![send(4)];
        let list = |p: &Project| heard(p).iter().enumerate().filter(|(_, h)| **h).map(|(b, _)| b + 1).collect::<Vec<_>>();
        assert_eq!(list(&p).len(), 16);

        let mut member = p.clone();
        member.mixer[0].solo = true;
        assert_eq!(list(&member), [1, 3, 4]);

        let mut group = p.clone();
        group.mixer[2].solo = true;
        assert_eq!(list(&group), [1, 2, 3]);
        let routing = Routing::new(&group);
        assert!(!flow_of(&group, &routing).passes(0, Some(3)), "the send of a member isn't part of the group");

        let mut muted = p;
        muted.mixer[2].muted = true;
        let heard = list(&muted);
        assert!(heard.contains(&1) && !heard.contains(&2) && !heard.contains(&3), "{heard:?}");
    }
}
