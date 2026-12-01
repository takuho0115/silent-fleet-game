//! 達成条件の判定（3.7）。条件の種類で分岐し、海域の ID では分岐しない。

use std::fmt::Debug;

use crate::scenario::{Circle, Figure};
use crate::units::{
    Achievement, Containment, Depth, Gate, HorizontalPosition, Position, SignedArea,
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

/// 達成条件。開始時に海域定義の図形から作る。場合ごとの型（`CrossLine`・`LeaveCircle`・`Surface`）が実装する。
pub trait Goal: Debug + Send + Sync {
    /// フレームの終わりの位置 `current` と前のフレームの位置 `previous` で判定する。
    /// 氷盤の照会が無いとき（海洋環境が無い）は、浮上位置の判定を飛ばす（SE-11）。
    fn achieved(
        &self,
        previous: HorizontalPosition,
        current: Position,
        ice: Option<&IceQuery<'_>>,
    ) -> Achievement;
}

/// 線分 `前の位置 → 今の位置` が突破線と交わり、今の位置が開始位置と反対の側にある。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossLine {
    from: HorizontalPosition,
    to: HorizontalPosition,
    start_side: Side,
}

/// 範囲の外へ出る。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeaveCircle {
    area: Circle,
}

impl LeaveCircle {
    pub fn new(area: Circle) -> LeaveCircle {
        LeaveCircle { area }
    }
}

/// ポリニアの中で、浮上位置の範囲と深度の上限の中にいる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    area: Circle,
    depth_limit: Depth,
}

impl Surface {
    pub fn new(area: Circle, depth_limit: Depth) -> Surface {
        Surface { area, depth_limit }
    }
}

impl CrossLine {
    /// 突破線の達成条件。開始位置がどちら側かを、ここで 1 度だけ決める。
    pub fn new(
        from: HorizontalPosition,
        to: HorizontalPosition,
        start: HorizontalPosition,
    ) -> CrossLine {
        CrossLine {
            from,
            to,
            start_side: side_of(from, to, start),
        }
    }
}

/// 海域定義の図形と開始位置から達成条件を作る。
pub fn goal_from_figure(figure: &dyn Figure, start: HorizontalPosition) -> Box<dyn Goal> {
    figure.goal(start)
}

/// 点 `a → b` を基準にした `c` の向きの符号付きの面積（外積）。正は左、負は右、0 は線の上。
fn cross(a: HorizontalPosition, b: HorizontalPosition, c: HorizontalPosition) -> SignedArea {
    let (ae, an) = (f64::from(a.east().get()), f64::from(a.north().get()));
    let (be, bn) = (f64::from(b.east().get()), f64::from(b.north().get()));
    let (ce, cn) = (f64::from(c.east().get()), f64::from(c.north().get()));
    let value = (be - ae) * (cn - an) - (bn - an) * (ce - ae);
    // f32 の座標どうしの積は f64 で必ず有限。届かない枝は 0（線の上）に落とす
    SignedArea::new(value).unwrap_or(SignedArea::cross(a, a))
}

fn side_of(from: HorizontalPosition, to: HorizontalPosition, p: HorizontalPosition) -> Side {
    let value = cross(from, to, p).get();
    if value > 0.0 {
        Side::Left
    } else if value < 0.0 {
        Side::Right
    } else {
        Side::On
    }
}

/// 反対の側へ移ったか。「今が線の上」は反対と見ない。行は今の側、列は開始の側（宣言順の添字で引く）。
const OPPOSITE_SIDE: [[Option<()>; 3]; 3] = [
    // 今が左: 開始が左なら反対ではない。右・線の上なら反対
    [None, Some(()), Some(())],
    // 今が右: 開始が右なら反対ではない。左・線の上なら反対
    [Some(()), None, Some(())],
    // 今が線の上: どの開始からも反対とは見ない
    [None, None, None],
];

fn opposite_side(now: Side, start: Side) -> Option<()> {
    OPPOSITE_SIDE[now as usize][start as usize]
}

/// 「内側」の印だけ `Some` にする（宣言順の添字で引く）。
fn inside(containment: Containment) -> Option<()> {
    containment.gate()
}

/// 点 `v` が、`a` と `b` を対角とする矩形の内側か（境界を含む）。内側のときだけ `Some`。
fn within_box(a: HorizontalPosition, b: HorizontalPosition, v: HorizontalPosition) -> Option<()> {
    let (ae, an) = (a.east().get(), a.north().get());
    let (be, bn) = (b.east().get(), b.north().get());
    let (ve, vn) = (v.east().get(), v.north().get());
    if ve >= ae.min(be) && ve <= ae.max(be) && vn >= an.min(bn) && vn <= an.max(bn) {
        Some(())
    } else {
        None
    }
}

/// 2 つの外積の符号が反対で、どちらも 0 でないとき（線分の両端が、互いの線の両側にある）。
fn straddles(first: SignedArea, second: SignedArea) -> Option<()> {
    let (x, y) = (first.get(), second.get());
    if (x > 0.0 && y < 0.0) || (x < 0.0 && y > 0.0) {
        Some(())
    } else {
        None
    }
}

/// 点 `c` が線分 `a → b` の上にあるとき（外積 `line` が 0 で、矩形の内側）。端点で接する場合を含む。
fn touching(
    line: SignedArea,
    a: HorizontalPosition,
    b: HorizontalPosition,
    c: HorizontalPosition,
) -> Option<()> {
    if line.get() == 0.0 {
        within_box(a, b, c)
    } else {
        None
    }
}

/// 端点で接する場合を含めて、2 つの線分が交わるか。交わるときだけ `Some`。
fn segments_intersect(
    p1: HorizontalPosition,
    p2: HorizontalPosition,
    q1: HorizontalPosition,
    q2: HorizontalPosition,
) -> Option<()> {
    let d1 = cross(q1, q2, p1);
    let d2 = cross(q1, q2, p2);
    let d3 = cross(p1, p2, q1);
    let d4 = cross(p1, p2, q2);
    straddles(d1, d2)
        .and_then(|()| straddles(d3, d4))
        .or_else(|| {
            [
                (d1, q1, q2, p1),
                (d2, q1, q2, p2),
                (d3, p1, p2, q1),
                (d4, p1, p2, q2),
            ]
            .into_iter()
            .find_map(|(line, a, b, c)| touching(line, a, b, c))
        })
}

impl Goal for CrossLine {
    fn achieved(
        &self,
        previous: HorizontalPosition,
        current: Position,
        _ice: Option<&IceQuery<'_>>,
    ) -> Achievement {
        let here: HorizontalPosition = current.horizontal();
        let now: Side = side_of(self.from, self.to, here);
        opposite_side(now, self.start_side)
            .and_then(|()| segments_intersect(previous, here, self.from, self.to))
            .map_or(Achievement::NotYet, |()| Achievement::Achieved)
    }
}

impl Goal for LeaveCircle {
    fn achieved(
        &self,
        _previous: HorizontalPosition,
        current: Position,
        _ice: Option<&IceQuery<'_>>,
    ) -> Achievement {
        inside(self.area.contains_inclusive(current.horizontal()))
            .map_or(Achievement::Achieved, |()| Achievement::NotYet)
    }
}

impl Goal for Surface {
    /// 氷盤の照会が無いとき（海洋環境が無い）は、浮上位置の判定を飛ばす（SE-11）。
    fn achieved(
        &self,
        _previous: HorizontalPosition,
        current: Position,
        ice: Option<&IceQuery<'_>>,
    ) -> Achievement {
        let here: HorizontalPosition = current.horizontal();
        ice.and_then(|ice| ice(here).map_or(Some(()), |_| None))
            .and_then(|()| inside(self.area.contains_inclusive(here)))
            .filter(|_| current.depth() <= self.depth_limit)
            .map_or(Achievement::NotYet, |()| Achievement::Achieved)
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    /// 側の全部の値（宣言順）。表の長さと添字を確かめる。
    const SIDES: [Side; 3] = [Side::Left, Side::Right, Side::On];

    fn position_of(side: Side) -> usize {
        match side {
            Side::Left => 0,
            Side::Right => 1,
            Side::On => 2,
        }
    }

    #[test]
    fn side_index_follows_declaration_order() {
        for (i, side) in SIDES.iter().enumerate() {
            assert_eq!(*side as usize, i);
            assert_eq!(position_of(*side), i);
        }
    }

    #[test]
    fn opposite_side_table_matches_the_design_for_every_pair() {
        // 期待する値は「今が線の上ではなく、開始の側と違う」の定義を別の書き方で書いたもの。
        for now in SIDES {
            for start in SIDES {
                let expected: bool = match (now, start) {
                    (Side::On, _) => false,
                    (n, s) => n != s,
                };
                assert_eq!(
                    opposite_side(now, start).is_some(),
                    expected,
                    "{now:?} {start:?}"
                );
            }
        }
    }
}
