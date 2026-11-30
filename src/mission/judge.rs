//! 達成条件の判定（3.7）。条件の種類で分岐し、海域の ID では分岐しない。

use crate::scenario::{Circle, Figure};
use crate::units::{Depth, Finite, HorizontalPosition, Position};

/// 浮上位置の深度の上限（m）。C-02 の図形は水平の範囲しか持たないため、判定する側が持つ（設計 M-02 の前提）。
pub const SURFACING_DEPTH_LIMIT_M: f32 = 30.0; // primitive-ok: 型定義に 浮上位置の深度の上限 の型が無い

/// C-03 に照会した氷盤の下面の深度。「なし」はポリニアの中（または氷盤が無い）。
pub type IceQuery<'a> = dyn Fn(HorizontalPosition) -> Option<Depth> + 'a;

/// 直線のどちら側か。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    On,
}

/// 達成条件。開始時に海域定義の図形から作る。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    /// 線分 `前の位置 → 今の位置` が突破線と交わり、今の位置が開始位置と反対の側にある。
    CrossLine { from: HorizontalPosition, to: HorizontalPosition, start_side: Side },
    /// 範囲の外へ出る。
    LeaveCircle(Circle),
    /// ポリニアの中で、浮上位置の範囲と深度の上限の中にいる。
    Surface { area: Circle, depth_limit: Depth },
}

type Point = (f64, f64); // primitive-ok: 計算の途中値

fn point(position: HorizontalPosition) -> Point {
    (f64::from(position.east().get()), f64::from(position.north().get()))
}

fn cross(a: Point, b: Point, c: Point) -> f64 { // primitive-ok: 計算の途中値
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn side_of(from: Point, to: Point, p: Point) -> Side {
    let value: f64 = cross(from, to, p); // primitive-ok: 計算の途中値
    if value > 0.0 {
        Side::Left
    } else if value < 0.0 {
        Side::Right
    } else {
        Side::On
    }
}

fn within(a: f64, b: f64, v: f64) -> bool { // primitive-ok: 計算の途中値
    v >= a.min(b) && v <= a.max(b)
}

/// 端点で接する場合を含めて、2 つの線分が交わるか。
fn segments_intersect(p1: Point, p2: Point, q1: Point, q2: Point) -> bool { // primitive-ok: 真偽の判定結果
    let d1: f64 = cross(q1, q2, p1); // primitive-ok: 計算の途中値
    let d2: f64 = cross(q1, q2, p2); // primitive-ok: 計算の途中値
    let d3: f64 = cross(p1, p2, q1); // primitive-ok: 計算の途中値
    let d4: f64 = cross(p1, p2, q2); // primitive-ok: 計算の途中値
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let on_segment = |a: Point, b: Point, c: Point| within(a.0, b.0, c.0) && within(a.1, b.1, c.1);
    (d1 == 0.0 && on_segment(q1, q2, p1))
        || (d2 == 0.0 && on_segment(q1, q2, p2))
        || (d3 == 0.0 && on_segment(p1, p2, q1))
        || (d4 == 0.0 && on_segment(p1, p2, q2))
}

impl Goal {
    /// 海域定義の図形と開始位置から作る。
    pub fn from_figure(figure: Figure, start: HorizontalPosition) -> Goal {
        match figure {
            Figure::BreakthroughLine { from, to } => {
                Goal::CrossLine { from, to, start_side: side_of(point(from), point(to), point(start)) }
            }
            Figure::EncirclementArea(circle) => Goal::LeaveCircle(circle),
            Figure::SurfacingPosition(circle) => Goal::Surface { area: circle, depth_limit: surfacing_depth_limit() },
        }
    }

    /// フレームの終わりの位置 `current` と前のフレームの位置 `previous` で判定する。
    /// 氷盤の照会が無いとき（海洋環境が無い）は、浮上位置の判定を飛ばす（SE-11）。
    pub fn achieved(self, previous: HorizontalPosition, current: Position, ice: Option<&IceQuery<'_>>) -> bool { // primitive-ok: 真偽の判定結果
        let here: HorizontalPosition = current.horizontal();
        match self {
            Goal::CrossLine { from, to, start_side } => {
                let (line_from, line_to): (Point, Point) = (point(from), point(to));
                let now: Side = side_of(line_from, line_to, point(here));
                let opposite: bool = now != Side::On && now != start_side; // primitive-ok: 真偽の判定結果
                opposite && segments_intersect(point(previous), point(here), line_from, line_to)
            }
            Goal::LeaveCircle(circle) => !circle.contains_inclusive(here),
            Goal::Surface { area, depth_limit } => {
                let Some(ice) = ice else {
                    return false;
                };
                ice(here).is_none() && area.contains_inclusive(here) && current.depth() <= depth_limit
            }
        }
    }
}

fn surfacing_depth_limit() -> Depth {
    let raw: Finite = Finite::new(SURFACING_DEPTH_LIMIT_M).unwrap_or_else(|_| unreachable!("定数は有限"));
    Depth::new(raw).unwrap_or_else(|_| unreachable!("定数は 0 以上"))
}
