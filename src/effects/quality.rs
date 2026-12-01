//! 品質設定（低・中・高）と、描画方式ごとに使える効果の対応表。Bevy に依存しない。
//! 30 fps の下限を守るため、重い効果の量だけを品質で変える。

use crate::app::Backend;
use crate::units::{Count, Enablement, ParticleCount};

/// 品質。ブリッジ契約に切り替えの下令が無いので、既定は中。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectQuality {
    Low,
    #[default]
    Medium,
    High,
}

/// ある品質・描画方式で有効にする効果と、粒子の数の上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityProfile {
    pub bloom: Enablement,
    /// 周辺減光と色収差。
    pub lens_effects: Enablement,
    pub film_grain: Enablement,
    /// 光芒の板の枚数。0 なら描かない。
    pub shaft_cards: Count,
    pub caustics: Enablement,
    /// WebGPU のビルドだけ。
    pub depth_of_field: Enablement,
    pub marine_snow_max: ParticleCount,
    pub bubble_max: ParticleCount,
    pub cavitation_max: ParticleCount,
}

/// 品質ごとの効果の行。粒子の上限は設計 3.1.5（マリンスノー 1500・気泡 600・キャビテーション 400）を基準にする（宣言順の添字で引く）。被写界深度は描画方式にも依るので、下の 2 次元の表で別に決める。
const PROFILE_ROWS: [QualityProfile; 3] = [
    QualityProfile {
        bloom: Enablement::Disabled,
        lens_effects: Enablement::Disabled,
        film_grain: Enablement::Disabled,
        shaft_cards: Count::ZERO,
        caustics: Enablement::Disabled,
        depth_of_field: Enablement::Disabled,
        marine_snow_max: ParticleCount::from_const(1500 / 4),
        bubble_max: ParticleCount::from_const(600 / 4),
        cavitation_max: ParticleCount::from_const(400 / 4),
    },
    QualityProfile {
        bloom: Enablement::Enabled,
        lens_effects: Enablement::Enabled,
        film_grain: Enablement::Enabled,
        shaft_cards: Count::from_const(12),
        caustics: Enablement::Enabled,
        depth_of_field: Enablement::Disabled,
        marine_snow_max: ParticleCount::from_const(1500 * 2 / 3),
        bubble_max: ParticleCount::from_const(600 * 2 / 3),
        cavitation_max: ParticleCount::from_const(400 * 2 / 3),
    },
    QualityProfile {
        bloom: Enablement::Enabled,
        lens_effects: Enablement::Enabled,
        film_grain: Enablement::Enabled,
        shaft_cards: Count::from_const(24),
        caustics: Enablement::Enabled,
        depth_of_field: Enablement::Disabled,
        marine_snow_max: ParticleCount::from_const(1500),
        bubble_max: ParticleCount::from_const(600),
        cavitation_max: ParticleCount::from_const(400),
    },
];

/// 被写界深度の表。行は品質、列は描画方式（宣言順の添字）。WebGPU の高品質だけ有効。
const DEPTH_OF_FIELD: [[Enablement; 2]; 3] = [
    [Enablement::Disabled, Enablement::Disabled],
    [Enablement::Disabled, Enablement::Disabled],
    [Enablement::Enabled, Enablement::Disabled],
];

impl EffectQuality {
    pub fn profile(self, backend: Backend) -> QualityProfile {
        let row: QualityProfile = PROFILE_ROWS[self as usize];
        QualityProfile {
            depth_of_field: DEPTH_OF_FIELD[self as usize][backend as usize],
            ..row
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_effects_grow_with_quality() {
        let low = EffectQuality::Low.profile(Backend::WebGpu);
        let mid = EffectQuality::Medium.profile(Backend::WebGpu);
        let high = EffectQuality::High.profile(Backend::WebGpu);
        assert!(
            low.marine_snow_max < mid.marine_snow_max && mid.marine_snow_max < high.marine_snow_max
        );
        assert!(low.shaft_cards <= mid.shaft_cards && mid.shaft_cards < high.shaft_cards);
        assert_eq!(high.marine_snow_max, ParticleCount::from_const(1500));
        assert_eq!(high.bubble_max, ParticleCount::from_const(600));
        assert_eq!(high.cavitation_max, ParticleCount::from_const(400));
    }

    #[test]
    fn depth_of_field_is_webgpu_high_only() {
        for quality in [
            EffectQuality::Low,
            EffectQuality::Medium,
            EffectQuality::High,
        ] {
            assert_eq!(
                quality.profile(Backend::WebGl2).depth_of_field,
                Enablement::Disabled,
                "{quality:?}"
            );
        }
        assert_eq!(
            EffectQuality::High.profile(Backend::WebGpu).depth_of_field,
            Enablement::Enabled
        );
        assert_eq!(
            EffectQuality::Medium
                .profile(Backend::WebGpu)
                .depth_of_field,
            Enablement::Disabled
        );
    }

    #[test]
    fn low_turns_post_effects_off() {
        let low = EffectQuality::Low.profile(Backend::WebGl2);
        assert!(
            low.bloom == Enablement::Disabled
                && low.lens_effects == Enablement::Disabled
                && low.caustics == Enablement::Disabled
                && low.shaft_cards == Count::ZERO
        );
    }

    // BR-01・BR-03 の表と、値ごとの期待する中身を、網羅の match で別に書いたもの（2.1 の「値 → 期待する行」）。
    // 品質 × 描画方式の全部の組を 1 回ずつ引く（2.1 の 2 次元の決まり）。
    #[test]
    fn profile_rows_match_the_expected_values() {
        for quality in [
            EffectQuality::Low,
            EffectQuality::Medium,
            EffectQuality::High,
        ] {
            for backend in [Backend::WebGpu, Backend::WebGl2] {
                let profile: QualityProfile = quality.profile(backend);
                let expected_dof: Enablement = match (quality, backend) {
                    (EffectQuality::High, Backend::WebGpu) => Enablement::Enabled,
                    (EffectQuality::Low, Backend::WebGpu)
                    | (EffectQuality::Medium, Backend::WebGpu)
                    | (EffectQuality::Low, Backend::WebGl2)
                    | (EffectQuality::Medium, Backend::WebGl2)
                    | (EffectQuality::High, Backend::WebGl2) => Enablement::Disabled,
                };
                assert_eq!(
                    profile.depth_of_field, expected_dof,
                    "{quality:?} {backend:?}"
                );
                let expected_snow: u32 = match quality {
                    EffectQuality::Low => 375,
                    EffectQuality::Medium => 1000,
                    EffectQuality::High => 1500,
                };
                assert_eq!(profile.marine_snow_max.get(), expected_snow, "{quality:?}");
                let expected_cards: usize = match quality {
                    EffectQuality::Low => 0,
                    EffectQuality::Medium => 12,
                    EffectQuality::High => 24,
                };
                assert_eq!(profile.shaft_cards.get(), expected_cards, "{quality:?}");
            }
        }
    }

    #[test]
    fn profile_row_table_has_one_row_per_quality() {
        let qualities: [EffectQuality; 3] = [
            EffectQuality::Low,
            EffectQuality::Medium,
            EffectQuality::High,
        ];
        assert_eq!(PROFILE_ROWS.len(), qualities.len());
        assert_eq!(DEPTH_OF_FIELD.len(), qualities.len());
        for (index, quality) in qualities.into_iter().enumerate() {
            assert_eq!(quality as usize, index);
        }
    }
}
