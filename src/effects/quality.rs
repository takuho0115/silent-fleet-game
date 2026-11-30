//! 品質設定（低・中・高）と、描画方式ごとに使える効果の対応表。Bevy に依存しない。
//! 30 fps の下限を守るため、重い効果の量だけを品質で変える。

use crate::app::Backend;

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
    pub bloom: bool,               // primitive-ok: 効果の有無
    /// 周辺減光と色収差。
    pub lens_effects: bool,        // primitive-ok: 効果の有無
    pub film_grain: bool,          // primitive-ok: 効果の有無
    /// 光芒の板の枚数。0 なら描かない。
    pub shaft_cards: usize,        // primitive-ok: 個数
    pub caustics: bool,            // primitive-ok: 効果の有無
    /// WebGPU のビルドだけ。
    pub depth_of_field: bool,      // primitive-ok: 効果の有無
    pub marine_snow_max: usize,    // primitive-ok: 個数
    pub bubble_max: usize,         // primitive-ok: 個数
    pub cavitation_max: usize,     // primitive-ok: 個数
}

/// 設計 3.1.5 の上限（マリンスノー 1500・気泡 600・キャビテーション 400）。
const HIGH_SNOW: usize = 1500; // primitive-ok: 設計の値
const HIGH_BUBBLES: usize = 600; // primitive-ok: 設計の値
const HIGH_CAVITATION: usize = 400; // primitive-ok: 設計の値

impl EffectQuality {
    pub fn profile(self, backend: Backend) -> QualityProfile {
        let webgpu: bool = backend == Backend::WebGpu; // primitive-ok: 描画方式の判定
        match self {
            EffectQuality::Low => QualityProfile {
                bloom: false,
                lens_effects: false,
                film_grain: false,
                shaft_cards: 0,
                caustics: false,
                depth_of_field: false,
                marine_snow_max: HIGH_SNOW / 4,
                bubble_max: HIGH_BUBBLES / 4,
                cavitation_max: HIGH_CAVITATION / 4,
            },
            EffectQuality::Medium => QualityProfile {
                bloom: true,
                lens_effects: true,
                film_grain: true,
                shaft_cards: 12,
                caustics: true,
                depth_of_field: false,
                marine_snow_max: HIGH_SNOW * 2 / 3,
                bubble_max: HIGH_BUBBLES * 2 / 3,
                cavitation_max: HIGH_CAVITATION * 2 / 3,
            },
            EffectQuality::High => QualityProfile {
                bloom: true,
                lens_effects: true,
                film_grain: true,
                shaft_cards: 24,
                caustics: true,
                depth_of_field: webgpu,
                marine_snow_max: HIGH_SNOW,
                bubble_max: HIGH_BUBBLES,
                cavitation_max: HIGH_CAVITATION,
            },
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
        assert!(low.marine_snow_max < mid.marine_snow_max && mid.marine_snow_max < high.marine_snow_max);
        assert!(low.shaft_cards <= mid.shaft_cards && mid.shaft_cards < high.shaft_cards);
        assert_eq!(high.marine_snow_max, 1500);
        assert_eq!(high.bubble_max, 600);
        assert_eq!(high.cavitation_max, 400);
    }

    #[test]
    fn depth_of_field_is_webgpu_high_only() {
        for quality in [EffectQuality::Low, EffectQuality::Medium, EffectQuality::High] {
            assert!(!quality.profile(Backend::WebGl2).depth_of_field, "{quality:?}");
        }
        assert!(EffectQuality::High.profile(Backend::WebGpu).depth_of_field);
        assert!(!EffectQuality::Medium.profile(Backend::WebGpu).depth_of_field);
    }

    #[test]
    fn low_turns_post_effects_off() {
        let low = EffectQuality::Low.profile(Backend::WebGl2);
        assert!(!low.bloom && !low.lens_effects && !low.caustics && low.shaft_cards == 0);
    }
}
