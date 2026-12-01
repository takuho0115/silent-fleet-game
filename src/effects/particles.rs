//! マリンスノー・気泡・キャビテーションの実体。
//! 粒の位置は「効果の時計」と種から決まる。一時停止中は時計が進まず、粒も止まる。

use bevy::prelude::*;

use super::motion::{
    bubble_emission_per_s, cavitation_amount, marine_snow_count, marine_snow_size_m, rise_bubble,
    wrap_around,
};
use super::{EffectClock, EffectSettings, backend_of};
use crate::app::ActiveBackend;
use crate::camera::{MainCamera, heading_direction};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BubbleKind {
    Trail,
    Cavitation,
}

/// 気泡 1 粒の状態。待機中は見えず、上昇中だけ位置を持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
enum BubbleState {
    Idle,
    Rising {
        position: Vec3,
        velocity: Vec3,
        age: Seconds,
        life: Seconds,
        size: Distance,
    },
}

#[derive(Component)]
pub(super) struct Bubble {
    kind: BubbleKind,
    slot: ItemIndex,
    state: BubbleState,
}

/// 粒の実体を最大数ぶん作る。見せる数は毎フレーム品質と深度で決める。
pub(super) fn spawn_pools(
    mut commands: Commands,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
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
                    state: BubbleState::Idle,
                },
                Mesh3d(unit.clone()),
                MeshMaterial3d(bubble.clone()),
                Transform::default(),
                Visibility::Hidden,
            ));
        }
    }
}

pub(super) fn update_marine_snow(
    effects: Res<EffectClock>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    camera: Query<&Transform, (With<MainCamera>, Without<MarineSnow>)>,
    mut snow: Query<(&MarineSnow, &mut Transform, &mut Visibility)>,
) {
    let Ok(eye) = camera.single() else {
        return;
    };
    let center: Vec3 = eye.translation;
    if !center.is_finite() {
        return;
    }
    let profile = settings.profile(backend_of(backend.as_deref()));
    let Some(depth) = crate::camera::depth_at(center) else {
        return;
    };
    let active: Count = marine_snow_count(depth, profile.marine_snow_max).as_count();
    let sink = effects.running_secs.get() * SNOW_SINK_MPS.get();
    let metres = |raw| SignedMetres::from_finite(Finite::or_zero(raw));
    for (particle, mut transform, mut visibility) in &mut snow {
        if !particle.index.is_below(active) {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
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
    }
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
    let (stern, heading, trail_rate, cavitation_rate) = match emission {
        Some((s, h, t, c)) if s.is_finite() => (Some(s), h, t, c),
        _ => (
            None,
            Vec3::NEG_Z,
            RatePerSecond::from_const(0.0),
            RatePerSecond::from_const(0.0),
        ),
    };
    // 持ち越しは上限 8（1 フレーム分の発生の上限）で頭打ちにする。EmissionBudget の型がこの範囲を保つ。
    carry.0 =
        EmissionBudget::saturating(Finite::or_zero(carry.0.get() + trail_rate.get() * dt.get()));
    carry.1 = EmissionBudget::saturating(Finite::or_zero(
        carry.1.get() + cavitation_rate.get() * dt.get(),
    ));
    let sideways: Vec3 = Vec3::Y.cross(heading).normalize_or_zero();

    for (mut bubble, mut transform, mut visibility) in &mut bubbles {
        let limit: ParticleCount = match bubble.kind {
            BubbleKind::Trail => profile.bubble_max,
            BubbleKind::Cavitation => profile.cavitation_max,
        };
        if let BubbleState::Rising {
            position,
            velocity,
            age,
            life,
            size,
        } = bubble.state
        {
            let aged: Seconds = age + Seconds::from(dt);
            let drag: UnitFraction = UnitFraction::from_raw_clamped(1.0 - 1.5 * dt.get());
            let slowed: Vec3 =
                Vec3::new(velocity.x * drag.get(), velocity.y, velocity.z * drag.get());
            let rise: MetersPerSecond = MetersPerSecond::new(Finite::or_zero(slowed.y));
            // 粒は海面より下でだけ上昇する（y が負）ので、深さは -y で表せる。
            let depth: Depth = Depth::from_raw_clamped(-position.y);
            match rise_bubble(depth, rise, dt) {
                Some(next) if bubble.slot.is_below(limit.as_count()) && aged.get() < life.get() => {
                    bubble.state = BubbleState::Rising {
                        position: Vec3::new(
                            position.x + slowed.x * dt.get(),
                            -next.get(),
                            position.z + slowed.z * dt.get(),
                        ),
                        velocity: slowed,
                        age: aged,
                        life,
                        size,
                    };
                }
                _ => bubble.state = BubbleState::Idle,
            }
        }
        if bubble.state == BubbleState::Idle && bubble.slot.is_below(limit.as_count()) {
            let budget: &mut EmissionBudget = match bubble.kind {
                BubbleKind::Trail => &mut carry.0,
                BubbleKind::Cavitation => &mut carry.1,
            };
            if let (true, Some(origin)) = (budget.get() >= 1.0, stern) {
                *budget = EmissionBudget::saturating(Finite::or_zero(budget.get() - 1.0));
                *counter = counter.next();
                let seed: NoiseSeed = *counter;
                let roll = |channel: NoiseChannel| seed.hash01(channel).get();
                let (spread, velocity, life, size): (Vec3, Vec3, Seconds, Distance) = match bubble
                    .kind
                {
                    // スクリューの直後から細かい泡が後ろへ噴き出し、減速しながらゆっくり浮いて散る。
                    BubbleKind::Trail => (
                        sideways * (roll(NoiseChannel::new(1)) - 0.5) * 2.4
                            + Vec3::Y * (roll(NoiseChannel::new(2)) - 0.5) * 2.4,
                        -heading * (1.5 + roll(NoiseChannel::new(4)) * 2.0)
                            + sideways * (roll(NoiseChannel::new(5)) - 0.5) * 0.8
                            + Vec3::Y * (0.25 + roll(NoiseChannel::new(6)) * 0.35),
                        Seconds::saturating(Finite::or_zero(
                            3.0 + roll(NoiseChannel::new(7)) * 4.0,
                        )),
                        Distance::saturating(Finite::or_zero(
                            0.04 + roll(NoiseChannel::new(8)) * roll(NoiseChannel::new(9)) * 0.2,
                        )),
                    ),
                    BubbleKind::Cavitation => {
                        let angle = roll(NoiseChannel::new(3)) * std::f32::consts::TAU;
                        (
                            (sideways * angle.cos() + Vec3::Y * angle.sin())
                                * TIP_VORTEX_RADIUS_M.get(),
                            Vec3::new(0.0, CAVITATION_RISE_MPS.get(), 0.0) - heading * 0.8,
                            CAVITATION_LIFE_S,
                            Distance::from_const(0.1),
                        )
                    }
                };
                let start: Vec3 = origin + spread;
                if start.y < 0.0 {
                    bubble.state = BubbleState::Rising {
                        position: start,
                        velocity,
                        age: Seconds::from_const(0.0),
                        life,
                        size,
                    };
                }
            }
        }
        match bubble.state {
            BubbleState::Idle => {
                visibility.set_if_neq(Visibility::Hidden);
            }
            BubbleState::Rising {
                position,
                age,
                life,
                size,
                ..
            } => {
                transform.translation = position;
                // 終わりに向けて縮み、消えるときに急に消えない。
                transform.scale = Vec3::splat(
                    size.get() * (1.0 - (age.get() / life.get()).powi(2)).max(0.05), // primitive-ok: Bevy の Vec3 の成分の計算
                );
                visibility.set_if_neq(Visibility::Inherited);
            }
        }
    }
}
