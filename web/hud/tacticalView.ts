// C-25 戦術表示。探知中の目標・自艦の位置・達成条件の場所を平面の図に描き、魚雷とデコイの残りを表示し、
// 魚雷の目標を選ばせる（web-hud 3.5）。
// 目標の ID は不透明な値として扱い、加工しない（INV-34）。「選んだつもり」を持たず、表示は NTF-06 に従う。

import type { AreaInfo, GoalShape, TargetClassification, TargetContact } from "../logic/events";
import type { Designation, Presence } from "../logic/types";
import { toBearing, toDecoyStock, toDisplayText, toDistanceM, toFinite, toHeading, toPixelCoord, toTargetId, toTorpedoStock } from "../logic/values";
import type { AreaId, DecoyStock, DisplayText, DistanceM, Finite, Heading, HorizontalPosition, PixelCoord, TargetId, TorpedoStock } from "../logic/values";
import { ABSENT, findElement, toMissionPresence } from "./shared";
import type { MissionPresence, OrderSender, Subscriber } from "./shared";

/** 図の縮尺（距離の輪の半径の段階）。1〜5 が 2・5・10・20・50 km。 */
export type ScaleStage = 1 | 2 | 3 | 4 | 5;

const STAGES: readonly ScaleStage[] = [1, 2, 3, 4, 5];
/** 段階ごとの表示の半径（m）。探知できる距離が決まったら実機で調整する初期値（W-12）。 */
const STAGE_RADII_M = [2000, 5000, 10000, 20000, 50000] as const;
/** 段階を小さくするのは、1 つ小さい段階の半径のこの割合以下になったときだけ（境界で縮尺が行き来しないため）。 */
const SHRINK_RATIO = 0.7;
/** 図の目標の当たりの範囲（記号の中心からのピクセル）。 */
// 当たりの範囲は表示上の 12 px（CSS px）。描画の解像度に応じて、クリックのときに描画面の座標へ換算する。
const HIT_RADIUS_CSS_PX: PixelCoord = toPixelCoord(12)!;
/** 図の縁と描画面の端の間（ピクセル）。 */
const EDGE_MARGIN_PX = 14;

// 計算結果を描画面の座標にするとき、有限でない値は左上の角（ZERO_PX）に置く（WH-07。例外は投げない）。
// 0 と 7 は有限なので null にならない。
const ZERO_PX: PixelCoord = toPixelCoord(0)!;
/** 種別の記号の半径（描画面の座標）。 */
const MARK_RADIUS_PX: PixelCoord = toPixelCoord(7)!;

export interface ScaleInput {
  /** 推定位置が「あり」の目標のうち、自艦からいちばん遠いもの。「なし」の目標は縮尺を決めない。 */
  readonly farthestM: DistanceM | null;
  /** 達成条件の場所の、自艦にいちばん近い点。場所がまだ描けないときは null。 */
  readonly nearestGoalM: DistanceM | null;
  readonly current: ScaleStage;
}

/**
 * 縮尺の段階を決める。大きくするのは収まらなくなったときすぐ、小さくするのは
 * 1 つ小さい段階の半径の 70% 以下になったときだけ。達成条件の場所は、最も近い点が収まる段階を下限にする。
 */
export function chooseScaleStage(input: ScaleInput): ScaleStage {
  const start = STAGES.indexOf(input.current);
  let index = start < 0 ? 0 : start;
  const far: DistanceM | null = input.farthestM;
  if (far !== null) {
    while (index < STAGES.length - 1 && far > (STAGE_RADII_M[index] ?? Infinity)) index += 1;
    if (index === start) {
      while (index > 0 && far <= SHRINK_RATIO * (STAGE_RADII_M[index - 1] ?? 0)) index -= 1;
    }
  }
  const goal: DistanceM | null = input.nearestGoalM;
  if (goal !== null) {
    const floor = STAGE_RADII_M.findIndex((r) => r >= goal);
    index = Math.max(index, floor < 0 ? STAGES.length - 1 : floor);
  }
  return STAGES[index] ?? input.current;
}

export interface PressPoint {
  readonly x: PixelCoord;
  readonly y: PixelCoord;
}

export interface MarkPoint extends PressPoint {
  readonly id: TargetId;
}

/** 押した位置が当たりの範囲に入る目標のうち、中心にいちばん近いもの。無ければ null。 */
export function hitTestContact(
  marks: readonly MarkPoint[],
  press: PressPoint,
  radiusPx: PixelCoord = HIT_RADIUS_CSS_PX,
): { id: TargetId } | null {
  let best: { id: TargetId } | null = null;
  let bestDistance = Infinity;
  for (const m of marks) {
    const d = Math.hypot(m.x - press.x, m.y - press.y);
    if (d <= radiusPx && d < bestDistance) {
      best = { id: m.id };
      bestDistance = d;
    }
  }
  return best;
}

/** 図形の名前。 */
export type MarkShape = "circle" | "square" | "triangle" | "diamond" | "cross";

/** 種別ごとの記号を決める表（1 か所）。表に無い種別・特定できない種別は汎用の記号（菱形）にする。 */
export function classificationMark(classification: TargetClassification): MarkShape {
  switch (classification) {
    case "submarine":
      return "triangle";
    case "surface_ship":
      return "square";
    case "merchant_ship":
      return "circle";
    case "iceberg":
      return "cross";
    default:
      return "diamond";
  }
}

const CLASSIFICATION_LABELS = {
  unidentified: "種別不明",
  submarine: "潜水艦",
  surface_ship: "水上艦",
  merchant_ship: "商船",
  iceberg: "氷山",
} as const;

/** 種別の表示名。表に無い種別（想定外の値）は「種別不明」にする。 */
function classificationLabel(classification: TargetClassification) {
  return CLASSIFICATION_LABELS[classification] ?? CLASSIFICATION_LABELS.unidentified;
}

/** 図に描いた目標の記号の位置（描画面の座標）。 */
export interface ContactMark extends MarkPoint {
  readonly designated: Designation;
  readonly estimated: Presence;
}

export interface TacticalView {
  marks(): readonly ContactMark[];
  scaleStage(): ScaleStage;
  /** 達成条件の場所を描いているか。 */
  goalDrawn(): Presence;
}

interface DrawnMark extends ContactMark {
  readonly classification: TargetClassification;
}

interface Stock {
  readonly torpedo: TorpedoStock;
  readonly decoy: DecoyStock;
}

const COLORS = {
  background: "#04090c",
  ring: "#1c4a4a",
  text: "#3ee6c4",
  own: "#ffb000",
  contact: "#3ee6c4",
  designated: "#ff5a3c",
  goal: "#ffb000",
} as const;

/** 達成条件の図形の、自艦からいちばん近い点までの距離（m）。 */
function nearestGoalDistance(goal: GoalShape, own: HorizontalPosition): DistanceM | null {
  if (goal.kind === "crossing_line") {
    const ax = goal.from.eastM - own.eastM;
    const ay = goal.from.northM - own.northM;
    const bx = goal.to.eastM - own.eastM;
    const by = goal.to.northM - own.northM;
    const abx = bx - ax;
    const aby = by - ay;
    const len2 = abx * abx + aby * aby;
    const t = len2 === 0 ? 0 : Math.min(1, Math.max(0, -(ax * abx + ay * aby) / len2));
    return toDistanceM(Math.hypot(ax + abx * t, ay + aby * t));
  }
  const d = Math.hypot(goal.center.eastM - own.eastM, goal.center.northM - own.northM);
  return toDistanceM(Math.max(0, d - goal.radiusM));
}

function drawShape(g: CanvasRenderingContext2D, shape: MarkShape, x: PixelCoord, y: PixelCoord, r: PixelCoord): void {
  g.beginPath();
  switch (shape) {
    case "circle":
      g.arc(x, y, r, 0, Math.PI * 2);
      break;
    case "square":
      g.rect(x - r, y - r, r * 2, r * 2);
      break;
    case "triangle":
      g.moveTo(x, y - r);
      g.lineTo(x + r, y + r);
      g.lineTo(x - r, y + r);
      g.closePath();
      break;
    case "cross":
      g.moveTo(x - r, y - r);
      g.lineTo(x + r, y + r);
      g.moveTo(x + r, y - r);
      g.lineTo(x - r, y + r);
      break;
    case "diamond":
      g.moveTo(x, y - r);
      g.lineTo(x + r, y);
      g.lineTo(x, y + r);
      g.lineTo(x - r, y);
      g.closePath();
      break;
  }
}

export function createTacticalView(subscriber: Subscriber, sender: OrderSender, canvas: HTMLCanvasElement): TacticalView {
  const list = findElement<HTMLElement>("tactical-targets");
  const stockElement = findElement<HTMLElement>("weapon-stock");
  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext("2d");
  } catch {
    ctx = null;
  }
  if (ctx === null) console.warn("[hud] 戦術表示の描画面を得られないので、描きません");

  let areas: readonly AreaInfo[] = [];
  let presence: MissionPresence = ABSENT;
  let areaId: AreaId | null = null;
  let heading: Heading | null = null;
  let position: HorizontalPosition | null = null;
  let contacts: readonly TargetContact[] = [];
  let stock: Stock | null = null;
  let stage: ScaleStage = 1;
  let drawn: readonly DrawnMark[] = [];
  let goalOnScreen = false;
  let frameRequested = false;

  /** 進行中・一時停止のときだけ、目標・達成条件・残りを出す。 */
  function active() {
    return presence.kind === "present" && presence.phase !== "ended";
  }

  function designate(id: TargetId): void {
    sender.send({ kind: "designate_target", targetId: id });
  }

  /** 目標の一覧のボタン。同じ ID のボタンは作り直さず、内容だけを更新する（フォーカスを保つため）。 */
  const listButtons = new Map<TargetId, HTMLButtonElement>();

  function contactLabel(c: TargetContact): DisplayText {
    const kind = classificationLabel(c.classification);
    const estimate = c.estimate.position === null ? "推定なし" : "推定あり";
    return toDisplayText(`${kind} 方位 ${String(Math.round(c.bearing) % 360).padStart(3, "0")}° ${estimate}${c.designated ? " 指定中" : ""}`);
  }

  /**
   * 一覧を目標の並びに合わせる。残す目標のボタンは同じ要素のまま、消えた目標のボタンだけ外す。
   * ボタンを動かすとフォーカスが外れるので、フォーカスしていたボタンは動いたあと元に戻す。
   * 消えた目標がフォーカスを持っていたときは、同じ位置の次のボタン（無ければ一覧）へ移す（BODY に落とさない）。
   */
  function syncList(shown: readonly TargetContact[]): void {
    if (list === null) return;
    const host: HTMLElement = list;
    if (host.tabIndex < 0 && !host.hasAttribute("tabindex")) host.tabIndex = -1;
    const focused = document.activeElement;
    const focusedButton: HTMLButtonElement | null =
      focused instanceof HTMLButtonElement && host.contains(focused) ? focused : null;
    const focusedIndex = focusedButton === null ? -1 : Array.from(host.children).indexOf(focusedButton);

    const next = new Map<TargetId, HTMLButtonElement>();
    const ordered: HTMLButtonElement[] = [];
    for (const c of shown) {
      let b: HTMLButtonElement | undefined = listButtons.get(c.id);
      if (b === undefined) {
        const created: HTMLButtonElement = document.createElement("button");
        created.type = "button";
        created.addEventListener("click", () => designate(c.id));
        b = created;
      }
      b.textContent = contactLabel(c);
      b.setAttribute("aria-pressed", String(c.designated));
      b.classList.toggle("designated", c.designated);
      next.set(c.id, b);
      ordered.push(b);
    }

    for (const [id, b] of listButtons) {
      if (!next.has(id)) b.remove();
    }
    listButtons.clear();
    for (const [id, b] of next) listButtons.set(id, b);

    ordered.forEach((b, i) => {
      if (host.children[i] !== b) host.insertBefore(b, host.children[i] ?? null);
    });

    if (focusedButton !== null) {
      if (focusedButton.isConnected && host.contains(focusedButton)) {
        if (document.activeElement !== focusedButton) focusedButton.focus({ preventScroll: true });
      } else {
        const replacement = ordered[Math.min(focusedIndex, ordered.length - 1)];
        if (replacement !== undefined) replacement.focus({ preventScroll: true });
        else host.focus({ preventScroll: true });
      }
    }
  }

  function renderPanels(): void {
    if (list !== null) {
      syncList(active() ? contacts : []);
    }
    if (stockElement !== null) {
      const s: Stock | null = active() ? stock : null;
      if (s === null) {
        stockElement.replaceChildren();
      } else {
        const item = (label: "魚雷" | "デコイ", n: TorpedoStock | DecoyStock): HTMLSpanElement => {
          const e: HTMLSpanElement = document.createElement("span");
          e.className = n === 0 ? "stock depleted" : "stock";
          // 0 のときは見た目だけでなく文字でも示す（色だけに頼らない）。
          e.textContent = n === 0 ? `${label} ${n}（残りなし）` : `${label} ${n}`;
          return e;
        };
        stockElement.replaceChildren(item("魚雷", s.torpedo), item("デコイ", s.decoy));
      }
    }
  }

  function draw(): void {
    const width = canvas.width;
    const height = canvas.height;
    const cx = width / 2;
    const cy = height / 2;
    const edge = Math.max(1, Math.min(width, height) / 2 - EDGE_MARGIN_PX);
    const visible: readonly TargetContact[] = active() ? contacts : [];

    // 縮尺。推定位置が「あり」の目標だけが決める。達成条件の場所は、描ける間だけ下限になる。
    const goalShape: GoalShape | undefined = active() && areaId !== null ? areas.find((a) => a.id === areaId)?.goal : undefined;
    const goalVisible = goalShape !== undefined && position !== null;
    let farthest = -1;
    for (const c of visible) {
      const p = c.estimate.position;
      if (p !== null) farthest = Math.max(farthest, Math.hypot(p.eastM, p.northM));
    }
    stage = chooseScaleStage({
      farthestM: farthest < 0 ? null : toDistanceM(farthest),
      nearestGoalM: goalShape !== undefined && position !== null ? nearestGoalDistance(goalShape, position) : null,
      current: stage,
    });
    const radiusM = STAGE_RADII_M[STAGES.indexOf(stage)] ?? STAGE_RADII_M[4];
    const pxPerM = edge / radiusM;

    const marks: DrawnMark[] = [];
    const seen = new Set<TargetId>();
    for (const c of visible) {
      if (seen.has(c.id)) continue;
      seen.add(c.id);
      const p = c.estimate.position;
      let x: PixelCoord;
      let y: PixelCoord;
      if (p !== null) {
        // 推定位置は自艦からの相対位置。真方位が上なので、換算せずに描く。
        const dx = p.eastM * pxPerM;
        const dy = -p.northM * pxPerM;
        const len = Math.hypot(dx, dy);
        const k = len > edge ? edge / len : 1;
        x = toPixelCoord(cx + dx * k) ?? ZERO_PX;
        y = toPixelCoord(cy + dy * k) ?? ZERO_PX;
      } else {
        // 距離が分からないので位置は描かず、方位の向きの図の縁に出す。
        const rad = (c.bearing * Math.PI) / 180;
        x = toPixelCoord(cx + edge * Math.sin(rad)) ?? ZERO_PX;
        y = toPixelCoord(cy - edge * Math.cos(rad)) ?? ZERO_PX;
      }
      marks.push({
        id: c.id,
        x,
        y,
        designated: c.designated ? "designated" : "not_designated",
        estimated: p !== null ? "present" : "absent",
        classification: c.classification,
      });
    }
    drawn = marks;
    goalOnScreen = goalVisible;

    const g: CanvasRenderingContext2D | null = ctx;
    if (g === null) return;
    g.save();
    g.clearRect(0, 0, width, height);
    g.fillStyle = COLORS.background;
    g.fillRect(0, 0, width, height);

    // 距離の輪（2 本）。距離を文字で書く。
    g.strokeStyle = COLORS.ring;
    g.fillStyle = COLORS.text;
    g.lineWidth = 1;
    g.font = "11px monospace";
    for (const ratio of [0.5, 1]) {
      g.beginPath();
      g.arc(cx, cy, edge * ratio, 0, Math.PI * 2);
      g.stroke();
      g.fillText(`${(radiusM * ratio) / 1000} km`, cx + 4, cy - edge * ratio + 12);
    }

    // 達成条件の場所。目標の記号と区別がつくよう、破線と形を変える。
    const own: HorizontalPosition | null = position;
    if (goalShape !== undefined && own !== null) {
      g.strokeStyle = COLORS.goal;
      g.fillStyle = COLORS.goal;
      g.lineWidth = 2;
      g.setLineDash([8, 4]);
      const at = (e: Finite, n: Finite): readonly [PixelCoord, PixelCoord] => [
        toPixelCoord(cx + (e - own.eastM) * pxPerM) ?? ZERO_PX,
        toPixelCoord(cy - (n - own.northM) * pxPerM) ?? ZERO_PX,
      ];
      if (goalShape.kind === "crossing_line") {
        const [x1, y1] = at(goalShape.from.eastM, goalShape.from.northM);
        const [x2, y2] = at(goalShape.to.eastM, goalShape.to.northM);
        g.beginPath();
        g.moveTo(x1, y1);
        g.lineTo(x2, y2);
        g.stroke();
        g.fillText("突破線", (x1 + x2) / 2 + 4, (y1 + y2) / 2 - 4);
      } else {
        const [x1, y1] = at(goalShape.center.eastM, goalShape.center.northM);
        g.beginPath();
        g.arc(x1, y1, Math.max(2, goalShape.radiusM * pxPerM), 0, Math.PI * 2);
        g.stroke();
        g.fillText(goalShape.kind === "surfacing_point" ? "浮上位置" : "包囲網の範囲", x1 + 4, y1 - 4);
      }
      g.setLineDash([]);
    }

    // 自艦。中心の固定の記号と、針路の向きの短い線。
    g.strokeStyle = COLORS.own;
    g.fillStyle = COLORS.own;
    g.lineWidth = 2;
    g.beginPath();
    g.arc(cx, cy, 4, 0, Math.PI * 2);
    g.fill();
    if (heading !== null) {
      const rad = (heading * Math.PI) / 180;
      g.beginPath();
      g.moveTo(cx, cy);
      g.lineTo(cx + 24 * Math.sin(rad), cy - 24 * Math.cos(rad));
      g.stroke();
    }

    // 目標
    for (const c of visible) {
      const m = marks.find((candidate) => candidate.id === c.id);
      if (m === undefined) continue;
      const color = m.designated === "designated" ? COLORS.designated : COLORS.contact;
      g.strokeStyle = color;
      g.fillStyle = color;
      g.globalAlpha = 0.35;
      g.lineWidth = 1;
      g.beginPath();
      g.moveTo(cx, cy);
      g.lineTo(m.x, m.y);
      g.stroke();
      g.globalAlpha = 1;
      const course = c.estimate.course;
      const speed = c.estimate.speed;
      if (m.estimated === "present" && course !== null && speed !== null) {
        const rad = (course * Math.PI) / 180;
        const len = Math.min(60, speed * 3);
        g.beginPath();
        g.moveTo(m.x, m.y);
        g.lineTo(m.x + len * Math.sin(rad), m.y - len * Math.cos(rad));
        g.stroke();
      }
      g.lineWidth = m.designated === "designated" ? 3 : 1.5;
      drawShape(g, classificationMark(c.classification), m.x, m.y, MARK_RADIUS_PX);
      // 推定が「ある」ものは塗り、「ない」ものは中抜きにする。
      if (m.estimated === "present") g.fill();
      else g.stroke();
      if (m.estimated === "present") g.stroke();
      if (m.designated === "designated") {
        // 指定中は二重の輪で見分けさせる（色だけで区別しない）。
        g.lineWidth = 2;
        g.beginPath();
        g.arc(m.x, m.y, 12, 0, Math.PI * 2);
        g.stroke();
        g.beginPath();
        g.arc(m.x, m.y, 16, 0, Math.PI * 2);
        g.stroke();
      }
    }
    g.restore();
  }

  function schedule(): void {
    if (frameRequested) return;
    frameRequested = true;
    window.requestAnimationFrame(() => {
      frameRequested = false;
      draw();
    });
  }

  canvas.addEventListener("click", (ev: MouseEvent) => {
    const rect = canvas.getBoundingClientRect();
    const sx = rect.width > 0 ? canvas.width / rect.width : 1;
    const sy = rect.height > 0 ? canvas.height / rect.height : 1;
    // 12 CSS px の当たりを、描画面の単位（canvas の画素）に換算する。
    const radius: PixelCoord = toPixelCoord(HIT_RADIUS_CSS_PX * sx) ?? HIT_RADIUS_CSS_PX;
    const hit = hitTestContact(
      drawn,
      {
        x: toPixelCoord((ev.clientX - rect.left) * sx) ?? ZERO_PX,
        y: toPixelCoord((ev.clientY - rect.top) * sy) ?? ZERO_PX,
      },
      radius,
    );
    if (hit !== null) designate(hit.id);
  });

  subscriber.subscribe("ready", (n) => {
    areas = n.areas;
    draw();
  });
  subscriber.subscribe("telemetry", (n) => {
    const h = toHeading(n.heading);
    if (h !== null) heading = h;
    const east = toFinite(n.position.eastM);
    const north = toFinite(n.position.northM);
    if (east !== null && north !== null) position = { eastM: east, northM: north };
    schedule();
  });
  subscriber.subscribe("tactical", (n) => {
    // 目標の ID が重複したときは先の 1 つだけを使う。想定外の値の目標は捨てる（WH-07）。
    const seen = new Set<TargetId>();
    const next: TargetContact[] = [];
    for (const c of n.contacts) {
      if (toTargetId(c.id) === null || toBearing(c.bearing) === null || seen.has(c.id)) continue;
      seen.add(c.id);
      next.push(c);
    }
    contacts = next;
    const torpedo = toTorpedoStock(n.torpedoStock);
    const decoy = toDecoyStock(n.decoyStock);
    if (torpedo !== null && decoy !== null) stock = { torpedo, decoy };
    renderPanels();
    schedule();
  });
  subscriber.subscribe("mission_state", (n) => {
    const next: MissionPresence | null = toMissionPresence(n);
    if (next === null) return;
    presence = next;
    areaId = n.areaId;
    if (!active()) {
      // 前の任務の目標を、次の任務に持ち越さない。
      contacts = [];
      stock = null;
      stage = 1;
    }
    renderPanels();
    draw();
  });
  renderPanels();

  return {
    marks: (): readonly ContactMark[] => drawn,
    scaleStage: (): ScaleStage => stage,
    goalDrawn: (): Presence => (goalOnScreen ? "present" : "absent"),
  };
}
