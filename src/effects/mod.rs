//! C-16 水中映像の写実表現。光芒・マリンスノー・気泡とキャビテーション・映像処理・NPC の艦の外観。
//! 量と動きの計算は `motion`・`quality` の純関数に置き、ここは Bevy の実体へ反映するだけにする。
//! コンピュートシェーダーを使わず、WebGPU と WebGL2 で同じ実装にする（設計 3.1.3）。

pub mod motion;
mod grain;
mod particles;
mod post;
pub mod quality;
mod shafts;
pub mod vessel_look;

use bevy::prelude::*;

use crate::app::{ActiveBackend, Backend, CurrentClock};
use crate::units::MissionClock;

pub use quality::{EffectQuality, QualityProfile};

/// 効果の設定。品質は描画方式ごとに決まる対応表で効果の量へ変わる。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectSettings {
    pub quality: EffectQuality,
}

impl EffectSettings {
    pub fn profile(&self, backend: Backend) -> QualityProfile {
        self.quality.profile(backend)
    }
}

/// 効果の時計（秒）。任務の時計が止まっている間は進まず、粒子と気泡が止まる。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct EffectClock {
    pub running_secs: f32, // primitive-ok: 型定義に 積算の秒 の型が無い
    /// このフレームで進んだ秒。一時停止中は 0。
    pub step_secs: f32, // primitive-ok: 型定義に 積算の秒 の型が無い
}

/// 一時停止なら 0、進行中は任務の時計の差、時計が無い（組み立ての外）ときはエンジンの差。
pub fn step_seconds(clock: Option<MissionClock>, engine_delta_s: f32) -> f32 { // primitive-ok: 計算の入出力
    match clock {
        Some(MissionClock::Running(dt)) => dt.get(),
        Some(MissionClock::Stopped) => 0.0,
        None => engine_delta_s.clamp(0.0, 1.0),
    }
}

pub(crate) fn backend_of(active: Option<&ActiveBackend>) -> Backend {
    active.map_or(Backend::WebGl2, |a| a.0)
}

pub struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EffectSettings>()
            .init_resource::<EffectClock>()
            .add_systems(Startup, (particles::spawn_pools, shafts::spawn_shafts))
            .add_systems(
                Update,
                (
                    advance_clock,
                    (grain::spawn_grain, grain::update_grain, particles::update_marine_snow, particles::update_bubbles, shafts::update_shafts, post::apply_post),
                )
                    .chain()
                    .in_set(crate::app::Step::C16Water),
            );
        #[cfg(feature = "dof")]
        app.add_systems(Update, post::update_focus.in_set(crate::app::Step::C16Water));
    }
}

fn advance_clock(
    time: Option<Res<Time>>,
    clock: Option<Res<CurrentClock>>,
    mut effects: ResMut<EffectClock>,
) {
    let engine: f32 = time.map_or(0.0, |t| t.delta_secs()); // primitive-ok: 計算の途中
    let step: f32 = step_seconds(clock.map(|c| c.0), engine); // primitive-ok: 計算の途中
    effects.step_secs = step;
    effects.running_secs += step;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{Finite, FrameDeltaSeconds};

    #[test]
    fn paused_clock_freezes_effects() {
        assert_eq!(step_seconds(Some(MissionClock::Stopped), 0.5), 0.0);
    }

    #[test]
    fn running_clock_uses_the_mission_delta() {
        let dt: FrameDeltaSeconds = FrameDeltaSeconds::new(Finite::new(0.25).expect("有限")).expect("0〜1");
        assert_eq!(step_seconds(Some(MissionClock::Running(dt)), 0.9), 0.25);
        assert_eq!(step_seconds(None, 5.0), 1.0);
    }
}
