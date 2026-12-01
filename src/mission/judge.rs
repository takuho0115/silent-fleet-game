//! 達成条件の判定（3.7）。条件の種類で分岐し、海域の ID では分岐しない。

use crate::scenario::{Circle, Figure};
use crate::units::{
    Achievement, Containment, Depth, HorizontalPosition, Intersection, Position, SideChange,
    SignedArea,
};

/// 浮上位置の深度の上限。C-02 の図形は水平の範囲しか持たないため、判定する側が持つ（設計 M-02 の前提）。
pub const SURFACING_DEPTH_LIMIT: Depth = Depth::from_const(30.0);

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
    CrossLine {
        from: HorizontalPosition,
        to: HorizontalPosition,
        start_side: Side,
    },
    /// 範囲の外へ出る。
    LeaveCircle(Circle),
    /// ポリニアの中で、浮上位置の範囲と深度の上限の中にいる。
    Surface { area: Circle, depth_limit: Depth },
}

/// 点 `a → b` を基準にした `c` の向きの符号付きの面積（外積）。正は左、負は右、0 は線の上。
fn cross(a: HorizontalPosition, b: HorizontalPosition, c: HorizontalPosition) -> SignedArea {
    let (ae, an) = (f64::from(a.east().get()), f64::from(a.north().get()));
    let (be, bn) = (f64::from(b.east().get()), f64::from(b.north().get()));
    let (ce, cn) = (f64::from(c.east().get()), f64::from(c.north().get()));
    let value = (be - ae) * (cn - an) - (bn - an) * (ce - ae);
    SignedArea::new(value).unwrap_or_else(|_| unreachable!("座標は有限なので外積も有限"))
}

fn side_of(from: HorizontalPosition, to: HorizontalPosition, p: HorizontalPosition) -> Side {
    let value = cross(from, to, p);
    if value.is_positive() {
        Side::Left
    } else if value.is_negative() {
        Side::Right
    } else {
        Side::On
    }
}

/// 点 `v` が、`a` と `b` を対角とする矩形の内側か（境界を含む）。
fn in_bounding_box(
    a: HorizontalPosition,
    b: HorizontalPosition,
    v: HorizontalPosition,
) -> Containment {
    let (ae, an) = (a.east().get(), a.north().get());
    let (be, bn) = (b.east().get(), b.north().get());
    let (ve, vn) = (v.east().get(), v.north().get());
    let inside = ve >= ae.min(be) && ve <= ae.max(be) && vn >= an.min(bn) && vn <= an.max(bn);
    if inside {
        Containment::Inside
    } else {
        Containment::Outside
    }
}

/// 端点で接する場合を含めて、2 つの線分が交わるか。
fn segments_intersect(
    p1: HorizontalPosition,
    p2: HorizontalPosition,
    q1: HorizontalPosition,
    q2: HorizontalPosition,
) -> Intersection {
    let d1 = cross(q1, q2, p1);
    let d2 = cross(q1, q2, p2);
    let d3 = cross(p1, p2, q1);
    let d4 = cross(p1, p2, q2);
    let straddles_p =
        (d1.is_positive() && d2.is_negative()) || (d1.is_negative() && d2.is_positive());
    let straddles_q =
        (d3.is_positive() && d4.is_negative()) || (d3.is_negative() && d4.is_positive());
    if straddles_p && straddles_q {
        return Intersection::Crosses;
    }
    let on_segment = |a, b, c| in_bounding_box(a, b, c) == Containment::Inside;
    let touches = (d1.is_zero() && on_segment(q1, q2, p1))
        || (d2.is_zero() && on_segment(q1, q2, p2))
        || (d3.is_zero() && on_segment(p1, p2, q1))
        || (d4.is_zero() && on_segment(p1, p2, q2));
    if touches {
        Intersection::Crosses
    } else {
        Intersection::Apart
    }
}

impl Goal {
    /// 海域定義の図形と開始位置から作る。
    pub fn from_figure(figure: Figure, start: HorizontalPosition) -> Goal {
        match figure {
            Figure::BreakthroughLine { from, to } => Goal::CrossLine {
                from,
                to,
                start_side: side_of(from, to, start),
            },
            Figure::EncirclementArea(circle) => Goal::LeaveCircle(circle),
            Figure::SurfacingPosition(circle) => Goal::Surface {
                area: circle,
                depth_limit: SURFACING_DEPTH_LIMIT,
            },
        }
    }

    /// フレームの終わりの位置 `current` と前のフレームの位置 `previous` で判定する。
    /// 氷盤の照会が無いとき（海洋環境が無い）は、浮上位置の判定を飛ばす（SE-11）。
    pub fn achieved(
        self,
        previous: HorizontalPosition,
        current: Position,
        ice: Option<&IceQuery<'_>>,
    ) -> Achievement {
        let here: HorizontalPosition = current.horizontal();
        match self {
            Goal::CrossLine {
                from,
                to,
                start_side,
            } => {
                let now = side_of(from, to, here);
                let change = if now != Side::On && now != start_side {
                    SideChange::Opposite
                } else {
                    SideChange::NotOpposite
                };
                if change == SideChange::Opposite
                    && segments_intersect(previous, here, from, to) == Intersection::Crosses
                {
                    Achievement::Achieved
                } else {
                    Achievement::NotYet
                }
            }
            Goal::LeaveCircle(circle) => {
                if circle.contains_inclusive(here) == Containment::Inside {
                    Achievement::NotYet
                } else {
                    Achievement::Achieved
                }
            }
            Goal::Surface { area, depth_limit } => {
                let Some(ice) = ice else {
                    return Achievement::NotYet;
                };
                if ice(here).is_none()
                    && area.contains_inclusive(here) == Containment::Inside
                    && current.depth() <= depth_limit
                {
                    Achievement::Achieved
                } else {
                    Achievement::NotYet
                }
            }
        }
    }
}
