//! F-02 探知の判定。Bevy に依存しない純関数。規則の番号は設計書 2.1.3 に合わせる。

use super::values::{
    BaffleRelation, DetectionBreakdown, DetectionState, DetectionThreshold, DetectionVerdict, Environment,
    LayerRelation, Listener, ListenerPreset, MaskingRelation, NotDetectedReason, SignalLevel, SoundSource,
    Thermocline,
};
use crate::units::{Bearing, Distance, Finite, Heading, Position};

/// 減衰が半分になる距離（m）。
pub(crate) const REFERENCE_DISTANCE: f32 = 1500.0; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 判定の対象にする最大距離（m）。
pub(crate) const CONSIDERATION_RANGE: f32 = 10_000.0; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 周囲の雑音（全海域で共通）。
const AMBIENT_NOISE: f32 = 0.01; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 探知を失う境界の係数。
const LOSS_RATIO: f32 = 0.8; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 雑音源の陰になる距離（m）。
pub(crate) const MASKING_RANGE: f32 = 600.0; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 雑音源の雑音を周囲の雑音に足す割合。
const MASKING_GAIN: f32 = 0.5; // primitive-ok: 型定義に 音響の定数 の型が無い
/// `Masked` とみなす足し分。
const MASKED_ENTER: f32 = 0.02; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 死角の出入りの履歴: 角度の余裕（度）。
const BAFFLE_ANGLE_MARGIN_DEG: f32 = 3.0; // primitive-ok: 型定義に 音響の定数 の型が無い
/// 死角の出入りの履歴: 距離の余裕の割合。
const BAFFLE_DISTANCE_MARGIN_RATIO: f32 = 0.10; // primitive-ok: 型定義に 音響の定数 の型が無い

fn threshold_of(preset: ListenerPreset) -> f32 { // primitive-ok: 型定義に 音響の定数 の型が無い
    match preset {
        ListenerPreset::OwnSonar => 0.015,
        ListenerPreset::EnemySubmarine => 0.020,
        ListenerPreset::EnemySurfaceShip => 0.025,
        ListenerPreset::EnemyHelicopter => 0.030,
    }
}

/// 2 点の幾何。方位は水平の距離が 0 のとき定まらず `None`。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Geometry {
    pub(crate) distance: Distance,
    pub(crate) horizontal: Distance,
    pub(crate) bearing: Option<Bearing>,
}

/// `from` から見た `to` の幾何。値が有限でなくなる入力では `None`（SE-11）。
pub(crate) fn geometry(from: Position, to: Position) -> Option<Geometry> {
    let east = to.horizontal().east().get() - from.horizontal().east().get();
    let north = to.horizontal().north().get() - from.horizontal().north().get();
    let down = to.depth().get() - from.depth().get();
    let horizontal = east.hypot(north);
    let distance = horizontal.hypot(down);
    let bearing = if horizontal > 0.0 {
        Some(Bearing::wrap(Finite::new(east.atan2(north).to_degrees()).ok()?))
    } else {
        None
    };
    Some(Geometry {
        distance: Distance::new(Finite::new(distance).ok()?).ok()?,
        horizontal: Distance::new(Finite::new(horizontal).ok()?).ok()?,
        bearing,
    })
}

/// 死角の出入りに履歴を持たせるための余裕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BaffleMargin {
    Exact,
    Widened,
}

pub(crate) fn baffle_relation(listener: &Listener, geometry: Option<Geometry>, margin: BaffleMargin) -> BaffleRelation {
    let Some(rear) = listener.rear else {
        return BaffleRelation::NoBaffle;
    };
    let Some(geometry) = geometry else {
        return BaffleRelation::Outside;
    };
    let Some(bearing) = geometry.bearing else {
        return BaffleRelation::Outside;
    };
    let Ok(behind_raw) = Finite::new(listener.heading.get() + 180.0) else {
        return BaffleRelation::Outside;
    };
    let behind: Heading = Heading::wrap(behind_raw);
    let Ok(bearing_raw) = Finite::new(bearing.get()) else {
        return BaffleRelation::Outside;
    };
    let off_axis = behind.delta_to(Heading::wrap(bearing_raw)).get().abs();
    let (angle_limit, distance_limit) = match margin {
        BaffleMargin::Exact => (rear.half_angle.get(), rear.max_distance.get()),
        BaffleMargin::Widened => (
            rear.half_angle.get() + BAFFLE_ANGLE_MARGIN_DEG,
            rear.max_distance.get() * (1.0 + BAFFLE_DISTANCE_MARGIN_RATIO),
        ),
    };
    if off_axis <= angle_limit && geometry.distance.get() <= distance_limit {
        BaffleRelation::Inside
    } else {
        BaffleRelation::Outside
    }
}

/// 層を挟むか。層の深度ちょうどは挟まない側として扱う。
pub(crate) fn layer_relation(thermocline: Option<Thermocline>, listener: Position, source: Position) -> LayerRelation {
    let Some(layer) = thermocline else {
        return LayerRelation::SameSide;
    };
    let line = layer.depth().get();
    let (l, s) = (listener.depth().get(), source.depth().get());
    if (l < line && s > line) || (l > line && s < line) {
        LayerRelation::Separated
    } else {
        LayerRelation::SameSide
    }
}

fn unreadable(thermocline_relation: LayerRelation) -> DetectionBreakdown {
    DetectionBreakdown {
        verdict: DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration),
        signal: SignalLevel::saturating(zero()),
        required: DetectionThreshold::saturating(zero()),
        layer: thermocline_relation,
        baffle: BaffleRelation::Outside,
        masking: MaskingRelation::NotMasked,
    }
}

fn zero() -> Finite {
    Finite::new(0.0).unwrap_or_else(|_| unreachable!())
}

/// 聞き手 1 つと音源 1 つの探知を判定する（FR-011、FR-017〜FR-020）。
pub fn evaluate_detection(listener: &Listener, source: &SoundSource, environment: &Environment) -> DetectionBreakdown {
    let layer = layer_relation(environment.thermocline, listener.position, source.position);
    let Some(geo) = geometry(listener.position, source.position) else {
        return unreadable(layer);
    };

    let baffle = baffle_relation(listener, Some(geo), BaffleMargin::Exact);

    let ratio = geo.distance.get() / REFERENCE_DISTANCE;
    let mut signal = source.noise.get() / (1.0 + ratio * ratio);
    if layer == LayerRelation::Separated {
        let strength = environment.thermocline.map_or(0.0, |t| t.strength().get());
        signal *= 1.0 - strength;
    }

    let mut masker_sum = 0.0_f32;
    for masker in &environment.maskers {
        let Some(between) = geometry(source.position, masker.position) else {
            continue;
        };
        let d_m = between.distance.get();
        if d_m <= MASKING_RANGE {
            masker_sum += masker.noise.get() * MASKING_GAIN * (1.0 - d_m / MASKING_RANGE);
        }
    }
    let masking = if masker_sum >= MASKED_ENTER { MaskingRelation::Masked } else { MaskingRelation::NotMasked };

    let required_raw = threshold_of(listener.preset) + AMBIENT_NOISE + masker_sum;
    let (Ok(signal_f), Ok(required_f)) = (Finite::new(signal), Finite::new(required_raw)) else {
        return unreadable(layer);
    };
    let signal_level = SignalLevel::saturating(signal_f);
    let required = DetectionThreshold::saturating(required_f);

    let verdict = if geo.distance.get() > CONSIDERATION_RANGE {
        DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration)
    } else if baffle == BaffleRelation::Inside {
        DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle)
    } else {
        let bar = match environment.previous {
            DetectionState::Detected => required.get() * LOSS_RATIO,
            DetectionState::NotDetected => required.get(),
        };
        if signal_level.get() >= bar {
            DetectionVerdict::Detected
        } else {
            DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold)
        }
    };

    DetectionBreakdown { verdict, signal: signal_level, required, layer, baffle, masking }
}
