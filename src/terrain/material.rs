//! 等深線を描く StandardMaterial の拡張。

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use crate::units::Meters;

pub const CONTOUR_INTERVAL_M: Meters = 50.0;
/// 何本おきに太線にするか。
const MAJOR_LINE_EVERY: f32 = 5.0;
const LINE_WIDTH_PX: f32 = 1.2;
const CONTOUR_SHADER_PATH: &str = "embedded://silent_fleet/terrain/contour.wesl";

pub type ContourMaterial = ExtendedMaterial<StandardMaterial, ContourExtension>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct ContourExtension {
    // 0〜99 は StandardMaterial が使う。WebGL2 は uniform を 16 バイト単位で揃える必要があるので Vec4 にする。
    #[uniform(100)]
    pub params: Vec4,
    #[uniform(101)]
    pub line_color: Vec4,
}

impl Default for ContourExtension {
    fn default() -> Self {
        Self {
            params: Vec4::new(CONTOUR_INTERVAL_M, LINE_WIDTH_PX, MAJOR_LINE_EVERY, 0.0),
            line_color: Vec4::new(0.2, 1.3, 1.7, 1.0),
        }
    }
}

impl MaterialExtension for ContourExtension {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(CONTOUR_SHADER_PATH.into())
    }
}
