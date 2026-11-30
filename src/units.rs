//! 単位つきの別名。型の取り違えを読み手が気づけるようにするためのもの。

pub type Degrees = f32;
pub type Meters = f32;
pub type Knots = f32;
pub type MetersPerSecond = f32;
pub type Seconds = f32;

/// 1 ノットあたりの m/s。
pub const KNOT_TO_MPS: f32 = 0.514_444;
