//! マリンスノー・気泡・キャビテーションの実体。
//! 粒の位置は「効果の時計」と種から決まる。一時停止中は時計が進まず、粒も止まる。

use bevy::prelude::*;

use super::motion::{
    bubble_emission_per_s, cavitation_amount, marine_snow_count, marine_snow_size_m, rise_bubble,
    wrap_around,
};
use super::{EffectClock, EffectSettings, backend_of, finite_point, when_inside};
use crate::app::ActiveBackend;
use crate::camera::{MainCamera, depth_at, heading_direction};
use crate::submarine::{OwnShip, OwnShipState};
use crate::units::{
    Count, Depth, Distance, EmissionBudget, Finite, FrameDeltaSeconds, ItemIndex, MetersPerSecond,
    NoiseChannel, NoiseSeed, ParticleCount, RatePerSecond, Seconds, SignedMetres, UnitFraction,
};

/// マリンスノーの箱の半分の幅（水平）と高さ。カメラの周りを巡回する。
const SNOW_HALF_XZ_M: Distance = Distance::from_const(70.0);
const SNOW_HALF_Y_M: Distance = Distance::from_const(40.0);
const SNOW_SINK_MPS: MetersPerSecond = MetersPerSecond::from_const(0.08);
const SNOW_POOL: ParticleCount = ParticleCount::from_const(1500);
const BUBBLE_POOL: ParticleCount = ParticleCount::from_const(600);
const CAVITATION_POOL: ParticleCount = ParticleCount::from_const(400);
/// 艦尾の位置（艦の中心から後ろへ。全長 110 m の半分とプロペラまで）。
const STERN_OFFSET_M: Distance = Distance::from_const(58.0);
/// 翼端渦の半径（m）。
const TIP_VORTEX_RADIUS_M: Distance = Distance::from_const(3.2);
const CAVITATION_RISE_MPS: MetersPerSecond = MetersPerSecond::from_const(0.7);
const CAVITATION_LIFE_S: Seconds = Seconds::from_const(1.5);

#[derive(Component)]
pub(super) struct MarineSnow {
    index: ItemIndex,
}

/// 気泡の種類（宣言順の添字で引く。トレイルが 0、キャビテーションが 1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BubbleKind {
    Trail,
    Cavitation,
}

/// 上昇中の気泡 1 粒の状態。待機中の粒は `Bubble::state` が `None`。
/// 待機と上昇の 2 つの状態のうち上昇だけがデータを持つので、`Option` で表す（型での表し方を参照）。
#[derive(Debug, Clone, Copy)]
struct Rising {
    position: Vec3,
    velocity: Vec3,
    age: Seconds,
    life: Seconds,
    size: Distance,
}

#[derive(Component)]
pub(super) struct Bubble {
    kind: BubbleKind,
    slot: ItemIndex,
    state: Option<Rising>,
}

/// 噴き出した粒の出発の散らばり・初速・寿命・大きさ。
#[derive(Debug, Clone, Copy)]
struct Spawn {
    spread: Vec3,
    velocity: Vec3,
    life: Seconds,
    size: Distance,
}

/// 噴き出しの規則（種類ごと。引数は、種・横向き・船首の向き）。宣言順の添字で引く。
type SpawnRule = fn(NoiseSeed, Vec3, Vec3) -> Spawn;
const SPAWN_RULES: [SpawnRule; 2] = [trail_spawn, cavitation_spawn];

/// スクリューの直後から細かい泡が後ろへ噴き出し、減速しながらゆっくり浮いて散る。
fn trail_spawn(seed: NoiseSeed, sideways: Vec3, heading: Vec3) -> Spawn {
    let roll = |channel: NoiseChannel| seed.hash01(channel).get();
    Spawn {
        spread: sideways * (roll(NoiseChannel::new(1)) - 0.5) * 2.4
            + Vec3::Y * (roll(NoiseChannel::new(2)) - 0.5) * 2.4,
        velocity: -heading * (1.5 + roll(NoiseChannel::new(4)) * 2.0)
            + sideways * (roll(NoiseChannel::new(5)) - 0.5) * 0.8
            + Vec3::Y * (0.25 + roll(NoiseChannel::new(6)) * 0.35),
        life: Seconds::saturating(Finite::or_zero(3.0 + roll(NoiseChannel::new(7)) * 4.0)),
        size: Distance::saturating(Finite::or_zero(
            0.04 + roll(NoiseChannel::new(8)) * roll(NoiseChannel::new(9)) * 0.2,
        )),
    }
}

/// プロペラの翼端渦に沿って、細い気泡の筋が上がる。
fn cavitation_spawn(seed: NoiseSeed, sideways: Vec3, heading: Vec3) -> Spawn {
    let roll = |channel: NoiseChannel| seed.hash01(channel).get();
    let angle = roll(NoiseChannel::new(3)) * std::f32::consts::TAU;
    Spawn {
        spread: (sideways * angle.cos() + Vec3::Y * angle.sin()) * TIP_VORTEX_RADIUS_M.get(),
        velocity: Vec3::new(0.0, CAVITATION_RISE_MPS.get(), 0.0) - heading * 0.8,
        life: CAVITATION_LIFE_S,
        size: Distance::from_const(0.1),
    }
}

/// 粒の実体を最大数ぶん作る。見せる数は毎フレーム品質と深度で決める。
pub(super) fn spawn_pools(
    mut commands: Commands,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    meshes
        .zip(materials)
        .into_iter()
        .for_each(|(mut meshes, mut materials)| {
            let unit: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(6, 4));
            let snow: Handle<StandardMaterial> = materials.add(StandardMaterial {
                base_color: Color::linear_rgba(0.9, 0.95, 1.0, 0.55),
                unlit: true,
                alpha_mode: AlphaMode::Add,
                ..default()
            });
            let bubble: Handle<StandardMaterial> = materials.add(StandardMaterial {
                base_color: Color::linear_rgba(0.8, 0.92, 1.0, 0.22),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            for index in 0..SNOW_POOL.as_count().get() {
                commands.spawn((
                    MarineSnow {
                        index: ItemIndex::new(index),
                    },
                    Mesh3d(unit.clone()),
                    MeshMaterial3d(snow.clone()),
                    Transform::default(),
                    Visibility::Hidden,
                ));
            }
            for (kind, pool) in [
                (BubbleKind::Trail, BUBBLE_POOL),
                (BubbleKind::Cavitation, CAVITATION_POOL),
            ] {
                for slot in 0..pool.as_count().get() {
                    commands.spawn((
                        Bubble {
                            kind,
                            slot: ItemIndex::new(slot),
                            state: None,
                        },
                        Mesh3d(unit.clone()),
                        MeshMaterial3d(bubble.clone()),
                        Transform::default(),
                        Visibility::Hidden,
                    ));
                }
            }
        });
}

pub(super) fn update_marine_snow(
    effects: Res<EffectClock>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    camera: Query<&Transform, (With<MainCamera>, Without<MarineSnow>)>,
    mut snow: Query<(&MarineSnow, &mut Transform, &mut Visibility)>,
) {
    let frame: Option<(Vec3, Depth)> = camera
        .single()
        .ok()
        .and_then(|eye| finite_point(eye.translation))
        .and_then(|center| depth_at(center).map(|depth| (center, depth)));
    let profile = settings.profile(backend_of(backend.as_deref()));
    frame.into_iter().for_each(|(center, depth)| {
        let active: Count = marine_snow_count(depth, profile.marine_snow_max).as_count();
        let sink = effects.running_secs.get() * SNOW_SINK_MPS.get();
        let metres = |raw| SignedMetres::from_finite(Finite::or_zero(raw));
        for (particle, mut transform, mut visibility) in &mut snow {
            // 数の外の粒は見せない。
            when_inside(particle.index.containment_in(active), ())
                .map(|()| {
                    let seed: NoiseSeed = NoiseSeed::from(particle.index);
                    let roll = |channel: NoiseChannel| seed.hash01(channel).get();
                    let sway = (effects.running_secs.get() * 0.3
                        + roll(NoiseChannel::new(7)) * std::f32::consts::TAU)
                        .sin()
                        * 0.4;
                    let base: Vec3 = Vec3::new(
                        (roll(NoiseChannel::new(1)) * 2.0 - 1.0) * SNOW_HALF_XZ_M.get() * 40.0,
                        (roll(NoiseChannel::new(2)) * 2.0 - 1.0) * SNOW_HALF_Y_M.get() * 40.0,
                        (roll(NoiseChannel::new(3)) * 2.0 - 1.0) * SNOW_HALF_XZ_M.get() * 40.0,
                    );
                    let wandering: Vec3 = base + Vec3::new(sway, -sink, -sway);
                    let position: Vec3 = Vec3::new(
                        wrap_around(metres(wandering.x), metres(center.x), SNOW_HALF_XZ_M).get(),
                        wrap_around(metres(wandering.y), metres(center.y), SNOW_HALF_Y_M).get(),
                        wrap_around(metres(wandering.z), metres(center.z), SNOW_HALF_XZ_M).get(),
                    );
                    transform.translation = position;
                    let size: Distance = marine_snow_size_m(Distance::saturating(Finite::or_zero(
                        position.distance(center),
                    )));
                    transform.scale = Vec3::splat(size.get());
                    // 海面より上には出さない。
                    let shown: Visibility = if position.y < 0.0 {
                        Visibility::Inherited
                    } else {
                        Visibility::Hidden
                    };
                    visibility.set_if_neq(shown);
                })
                .unwrap_or_else(|| {
                    visibility.set_if_neq(Visibility::Hidden);
                });
        }
    });
}

/// 上昇中の粒を 1 フレーム進める。海面に達したか寿命が尽きたら `None`（待機に戻す）。
fn advance_rising(
    rising: Rising,
    dt: FrameDeltaSeconds,
    slot: ItemIndex,
    limit: ParticleCount,
) -> Option<Rising> {
    let Rising {
        position,
        velocity,
        age,
        life,
        size,
    } = rising;
    let aged: Seconds = age + Seconds::from(dt);
    let drag: UnitFraction = UnitFraction::from_raw_clamped(1.0 - 1.5 * dt.get());
    let slowed: Vec3 = Vec3::new(velocity.x * drag.get(), velocity.y, velocity.z * drag.get());
    let rise: MetersPerSecond = MetersPerSecond::new(Finite::or_zero(slowed.y));
    // 粒は海面より下でだけ上昇する（y が負）ので、深さは -y で表せる。
    let depth: Depth = Depth::from_raw_clamped(-position.y);
    rise_bubble(depth, rise, dt)
        .filter(|_| aged.get() < life.get())
        .and_then(|next| when_inside(slot.containment_in(limit.as_count()), next))
        .map(|next| Rising {
            position: Vec3::new(
                position.x + slowed.x * dt.get(),
                -next.get(),
                position.z + slowed.z * dt.get(),
            ),
            velocity: slowed,
            age: aged,
            life,
            size,
        })
}

pub(super) fn update_bubbles(
    effects: Res<EffectClock>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    ship: Query<&OwnShipState, With<OwnShip>>,
    mut bubbles: Query<(&mut Bubble, &mut Transform, &mut Visibility)>,
    mut carry: Local<(EmissionBudget, EmissionBudget)>,
    mut counter: Local<NoiseSeed>,
) {
    let dt: FrameDeltaSeconds = effects.step_secs;
    if dt.get() <= 0.0 {
        return;
    }
    let profile = settings.profile(backend_of(backend.as_deref()));
    let emission = ship.single().ok().map(|state| {
        let position = state.position().horizontal();
        let heading: Vec3 = heading_direction(state.heading());
        let center: Vec3 = Vec3::new(
            position.east().get(),
            -state.depth().get(),
            -position.north().get(),
        );
        let stern: Vec3 = center - heading * STERN_OFFSET_M.get();
        let trail: RatePerSecond = bubble_emission_per_s(state.speed(), state.mode());
        let cavitation: RatePerSecond = RatePerSecond::saturating(Finite::or_zero(
            cavitation_amount(state.speed(), state.depth(), state.mode()).get() // primitive-ok: 計算の途中
                * profile.cavitation_max.get() as f32 // primitive-ok: 計算の途中
                / CAVITATION_LIFE_S.get(),
        ));
        (stern, heading, trail, cavitation)
    });
    // 艦尾の位置が有限のときだけ出す。そうでなければ、出す量は 0 にする（SE-11）。
    let emitter: Option<(Vec3, Vec3, RatePerSecond, RatePerSecond)> =
        emission.and_then(|(stern, heading, trail, cavitation)| {
            finite_point(stern).map(|stern| (stern, heading, trail, cavitation))
        });
    let (stern, heading, trail_rate, cavitation_rate) = emitter
        .map(|(stern, heading, trail, cavitation)| (Some(stern), heading, trail, cavitation))
        .unwrap_or((
            None,
            Vec3::NEG_Z,
            RatePerSecond::from_const(0.0),
            RatePerSecond::from_const(0.0),
        ));
    // 持ち越しは上限 8（1 フレーム分の発生の上限）で頭打ちにする。EmissionBudget の型がこの範囲を保つ。
    carry.0 =
        EmissionBudget::saturating(Finite::or_zero(carry.0.get() + trail_rate.get() * dt.get()));
    carry.1 = EmissionBudget::saturating(Finite::or_zero(
        carry.1.get() + cavitation_rate.get() * dt.get(),
    ));
    let sideways: Vec3 = Vec3::Y.cross(heading).normalize_or_zero();

    for (mut bubble, mut transform, mut visibility) in &mut bubbles {
        let kind: BubbleKind = bubble.kind;
        let slot: ItemIndex = bubble.slot;
        let limit: ParticleCount = [profile.bubble_max, profile.cavitation_max][kind as usize];

        // 上昇中の粒は進める。海面に達した粒と寿命が尽きた粒は待機に戻る。
        bubble.state = bubble
            .state
            .and_then(|rising| advance_rising(rising, dt, slot, limit));

        // 待機中で数の内側の粒は、種類の予算があれば噴き出す。
        let idle: Option<()> = bubble
            .state
            .map_or(Some(()), |_| None)
            .and_then(|()| when_inside(slot.containment_in(limit.as_count()), ()));
        let budgets: &mut (EmissionBudget, EmissionBudget) = &mut carry;
        let budget: Option<&mut EmissionBudget> = [&mut budgets.0, &mut budgets.1]
            .into_iter()
            .nth(kind as usize);
        let spawn: Option<(&mut EmissionBudget, Vec3)> = idle
            .and(budget)
            .filter(|budget| budget.get() >= 1.0)
            .zip(stern);
        spawn.into_iter().for_each(|(budget, origin)| {
            *budget = EmissionBudget::saturating(Finite::or_zero(budget.get() - 1.0));
            *counter = counter.next();
            let seed: NoiseSeed = *counter;
            let spawned: Spawn = (SPAWN_RULES[kind as usize])(seed, sideways, heading);
            let start: Vec3 = origin + spawned.spread;
            Some(start)
                .filter(|start| start.y < 0.0)
                .into_iter()
                .for_each(|start| {
                    bubble.state = Some(Rising {
                        position: start,
                        velocity: spawned.velocity,
                        age: Seconds::from_const(0.0),
                        life: spawned.life,
                        size: spawned.size,
                    });
                });
        });

        bubble
            .state
            .map(|rising| {
                transform.translation = rising.position;
                // 終わりに向けて縮み、消えるときに急に消えない。
                transform.scale = Vec3::splat(
                    rising.size.get()
                        * (1.0 - (rising.age.get() / rising.life.get()).powi(2)).max(0.05), // primitive-ok: Bevy の Vec3 の成分の計算
                );
                visibility.set_if_neq(Visibility::Inherited);
            })
            .unwrap_or_else(|| {
                visibility.set_if_neq(Visibility::Hidden);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // BR-01・BR-02 の表と、種類ごとの期待する値を網羅の match で別に書いたもの（2.1 の「値 → 期待する行」）。
    #[test]
    fn bubble_kind_rows_match_the_expected_values() {
        assert_eq!(SPAWN_RULES.len(), 2);
        for kind in [BubbleKind::Trail, BubbleKind::Cavitation] {
            let expected: usize = match kind {
                BubbleKind::Trail => 0,
                BubbleKind::Cavitation => 1,
            };
            assert_eq!(kind as usize, expected, "{kind:?}");
        }
    }

    #[test]
    fn spawn_rules_match_the_expected_values() {
        let seed: NoiseSeed = NoiseSeed::new(7);
        let trail: Spawn = (SPAWN_RULES[BubbleKind::Trail as usize])(seed, Vec3::X, Vec3::NEG_Z);
        let life: f32 = trail.life.get();
        assert!((3.0..=7.0).contains(&life), "{life}");
        let cavitation: Spawn =
            (SPAWN_RULES[BubbleKind::Cavitation as usize])(seed, Vec3::X, Vec3::NEG_Z);
        assert_eq!(cavitation.life.get(), CAVITATION_LIFE_S.get());
        assert_eq!(cavitation.size.get(), 0.1);
    }

    // 海面に達した粒は待機に戻る（Option が None になる）。
    #[test]
    fn a_bubble_reaching_the_surface_returns_to_idle() {
        let rising: Rising = Rising {
            position: Vec3::new(0.0, -0.5, 0.0),
            velocity: Vec3::new(0.0, 1.0, 0.0),
            age: Seconds::from_const(0.0),
            life: Seconds::from_const(10.0),
            size: Distance::from_const(0.1),
        };
        let dt: FrameDeltaSeconds = FrameDeltaSeconds::from_engine(1.0);
        let slot: ItemIndex = ItemIndex::new(0);
        let limit: ParticleCount = ParticleCount::from_const(10);
        assert!(advance_rising(rising, dt, slot, limit).is_none());
    }
}
