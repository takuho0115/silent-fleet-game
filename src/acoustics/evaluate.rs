//! F-02 探知の判定。Bevy に依存しない純関数。規則の番号は設計書 2.1.3 に合わせる。

use super::values::{
    BaffleRelation, DetectionBreakdown, DetectionState, DetectionVerdict, Environment,
    LayerRelation, Listener, ListenerPreset, NotDetectedReason, RearBaffle, SoundSource,
    Thermocline,
};
use crate::units::{
    AngleSpan, Bearing, DetectionThreshold, Distance, Finite, Heading, Masking, NoiseLevel,
    Position, SignalLevel, UnitFraction,
};

/// 減衰が半分になる距離（m）。
pub(crate) const REFERENCE_DISTANCE: Distance = Distance::from_const(1500.0);
/// 判定の対象にする最大距離（m）。
pub(crate) const CONSIDERATION_RANGE: Distance = Distance::from_const(10_000.0);
/// 周囲の雑音（全海域で共通）。
const AMBIENT_NOISE: NoiseLevel = NoiseLevel::from_const(0.01);
/// 探知を失う境界の係数。
const LOSS_RATIO: UnitFraction = UnitFraction::from_const(0.8);
/// 雑音源の陰になる距離（m）。
pub(crate) const MASKING_RANGE: Distance = Distance::from_const(600.0);
/// 雑音源の雑音を周囲の雑音に足す割合。
const MASKING_GAIN: UnitFraction = UnitFraction::from_const(0.5);
/// `Masked` とみなす足し分。
const MASKED_ENTER: NoiseLevel = NoiseLevel::from_const(0.02);
/// 死角の出入りの履歴: 角度の余裕（度）。
const BAFFLE_ANGLE_MARGIN_DEG: AngleSpan = AngleSpan::from_const(3.0);
/// 死角の出入りの履歴: 距離の余裕の割合。
const BAFFLE_DISTANCE_MARGIN_RATIO: UnitFraction = UnitFraction::from_const(0.10);

/// 聞き手の種類ごとのしきい値。宣言順の添字で引く（`ListenerPreset::ALL` と同じ順）。
const PRESET_THRESHOLDS: [DetectionThreshold; 4] = [
    DetectionThreshold::from_const(0.015),
    DetectionThreshold::from_const(0.020),
    DetectionThreshold::from_const(0.025),
    DetectionThreshold::from_const(0.030),
];

fn threshold_of(preset: ListenerPreset) -> DetectionThreshold {
    PRESET_THRESHOLDS[preset as usize]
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
        Some(Bearing::wrap(
            Finite::new(east.atan2(north).to_degrees()).ok()?,
        ))
    } else {
        None
    };
    Some(Geometry {
        distance: Distance::new(Finite::new(distance).ok()?).ok()?,
        horizontal: Distance::new(Finite::new(horizontal).ok()?).ok()?,
        bearing,
    })
}

/// 死角の出入りに履歴を持たせるための余裕。宣言順の添字で引く（`Exact` が 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BaffleMargin {
    Exact,
    Widened,
}

/// 聞き手の死角の中に、音源の方位と距離があれば `Some(())`。
fn rear_hit(
    heading: Heading,
    rear: RearBaffle,
    geometry: Geometry,
    margin: BaffleMargin,
) -> Option<()> {
    let bearing = geometry.bearing?;
    let behind = Heading::wrap(Finite::new(heading.get() + 180.0).ok()?);
    let off_axis = behind
        .delta_to(Heading::wrap(Finite::new(bearing.get()).ok()?))
        .get()
        .abs();
    let (angle_limit, distance_limit) = [
        (rear.half_angle.get(), rear.max_distance.get()),
        (
            rear.half_angle.get() + BAFFLE_ANGLE_MARGIN_DEG.get(),
            rear.max_distance.get() * (1.0 + BAFFLE_DISTANCE_MARGIN_RATIO.get()),
        ),
    ][margin as usize];
    if off_axis <= angle_limit && geometry.distance.get() <= distance_limit {
        Some(())
    } else {
        None
    }
}

pub(crate) fn baffle_relation(
    listener: &Listener,
    geometry: Option<Geometry>,
    margin: BaffleMargin,
) -> BaffleRelation {
    listener.rear.map_or(BaffleRelation::NoBaffle, |rear| {
        geometry
            .and_then(|geometry| rear_hit(listener.heading, rear, geometry, margin))
            .map_or(BaffleRelation::Outside, |()| BaffleRelation::Inside)
    })
}

/// 層を挟むか。層の深度ちょうどは挟まない側として扱う。
pub(crate) fn layer_relation(
    thermocline: Option<Thermocline>,
    listener: Position,
    source: Position,
) -> LayerRelation {
    thermocline.map_or(LayerRelation::SameSide, |layer| {
        let line = layer.depth().get();
        let (l, s) = (listener.depth().get(), source.depth().get());
        if (l < line && s > line) || (l > line && s < line) {
            LayerRelation::Separated
        } else {
            LayerRelation::SameSide
        }
    })
}

/// 読めない入力の判定。探知しない扱いにする（SE-11）。
fn unreadable(thermocline_relation: LayerRelation) -> (DetectionBreakdown, DetectionState) {
    (
        DetectionBreakdown {
            verdict: DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration),
            signal: SignalLevel::from_const(0.0),
            required: DetectionThreshold::from_const(f32::MIN_POSITIVE),
            layer: thermocline_relation,
            baffle: BaffleRelation::Outside,
            masking: Masking::Clear,
        },
        DetectionState::NotDetected,
    )
}

/// 死角の外での判定。直前に探知中なら、しきい値を `LOSS_RATIO` 倍に下げて探知を保つ。
fn threshold_verdict(
    signal: SignalLevel,
    required: DetectionThreshold,
    previous: DetectionState,
) -> (DetectionVerdict, DetectionState) {
    let bar = [required.get() * LOSS_RATIO.get(), required.get()][previous as usize];
    if signal.get() >= bar {
        (DetectionVerdict::Detected, DetectionState::Detected)
    } else {
        (
            DetectionVerdict::NotDetected(NotDetectedReason::BelowThreshold),
            DetectionState::NotDetected,
        )
    }
}

/// 幾何が読めたあとの判定。どこかの値が有限でなくなれば `None`。
fn judge(
    listener: &Listener,
    source: &SoundSource,
    environment: &Environment,
    layer: LayerRelation,
    geo: Geometry,
) -> Option<(DetectionBreakdown, DetectionState)> {
    let baffle = baffle_relation(listener, Some(geo), BaffleMargin::Exact);

    let ratio = geo.distance.get() / REFERENCE_DISTANCE.get();
    let strength = environment.thermocline.map_or(0.0, |t| t.strength().get());
    // 層を挟むときだけ信号が弱まる。挟まないときは 1 を掛けて変えない。
    let layer_factor = [1.0, 1.0 - strength][layer as usize];
    let signal = source.noise.get() / (1.0 + ratio * ratio) * layer_factor;

    let masker_sum = environment
        .maskers
        .iter()
        .filter_map(|masker| {
            let between = geometry(source.position, masker.position)?;
            let d_m = between.distance.get();
            if d_m <= MASKING_RANGE.get() {
                Some(masker.noise.get() * MASKING_GAIN.get() * (1.0 - d_m / MASKING_RANGE.get()))
            } else {
                None
            }
        })
        .fold(0.0_f32, |sum, added| sum + added);
    let masking = if masker_sum >= MASKED_ENTER.get() {
        Masking::Masked
    } else {
        Masking::Clear
    };

    let required_raw = threshold_of(listener.preset).get() + AMBIENT_NOISE.get() + masker_sum;
    let signal_f = Finite::new(signal).ok()?;
    let required_f = Finite::new(required_raw).ok()?;
    let signal_unit = Finite::new(signal_f.get().clamp(0.0, 1.0)).ok()?;
    let signal_level = SignalLevel::new(signal_unit).ok()?;
    // 下は 0 を含まない最小の値、上は 1 に丸める。
    let required_unit = Finite::new(required_f.get().clamp(f32::MIN_POSITIVE, 1.0)).ok()?;
    let required = DetectionThreshold::new(required_unit).ok()?;

    let (verdict, state) = if geo.distance.get() > CONSIDERATION_RANGE.get() {
        (
            DetectionVerdict::NotDetected(NotDetectedReason::OutOfConsideration),
            DetectionState::NotDetected,
        )
    } else {
        baffle.inside().map_or_else(
            || threshold_verdict(signal_level, required, environment.previous),
            |()| {
                (
                    DetectionVerdict::NotDetected(NotDetectedReason::InsideBaffle),
                    DetectionState::NotDetected,
                )
            },
        )
    };

    Some((
        DetectionBreakdown {
            verdict,
            signal: signal_level,
            required,
            layer,
            baffle,
            masking,
        },
        state,
    ))
}

/// 聞き手 1 つと音源 1 つの探知を判定する（FR-011、FR-017〜FR-020）。
pub fn evaluate_detection(
    listener: &Listener,
    source: &SoundSource,
    environment: &Environment,
) -> DetectionBreakdown {
    evaluate_with_state(listener, source, environment).0
}

/// 判定の内訳と、判定から決まる今の探知の状態。状態は判定の中で決めて返す（内訳の列挙を読み直さない）。
pub(crate) fn evaluate_with_state(
    listener: &Listener,
    source: &SoundSource,
    environment: &Environment,
) -> (DetectionBreakdown, DetectionState) {
    let layer = layer_relation(environment.thermocline, listener.position, source.position);
    geometry(listener.position, source.position)
        .and_then(|geo| judge(listener, source, environment, layer, geo))
        .unwrap_or_else(|| unreadable(layer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_threshold_table_matches_the_design_values() {
        for (index, preset) in ListenerPreset::ALL.into_iter().enumerate() {
            let expected = match preset {
                ListenerPreset::OwnSonar => 0.015,
                ListenerPreset::EnemySubmarine => 0.020,
                ListenerPreset::EnemySurfaceShip => 0.025,
                ListenerPreset::EnemyHelicopter => 0.030,
            };
            assert_eq!(preset as usize, index);
            assert_eq!(threshold_of(preset).get(), expected, "{preset:?}");
        }
    }

    #[test]
    fn detection_state_rows_pick_the_loss_bar_only_when_detected() {
        let required = DetectionThreshold::from_const(0.5);
        let on =
            [required.get() * LOSS_RATIO.get(), required.get()][DetectionState::Detected as usize];
        let off = [required.get() * LOSS_RATIO.get(), required.get()]
            [DetectionState::NotDetected as usize];
        assert_eq!(on, 0.5 * 0.8);
        assert_eq!(off, 0.5);
    }
}
