// C-22 下令の入力。下令欄・ボタン・キーを下令（CMD）にして送る（web-hud 2.1、3.2）。
// 下令を受け付けてよいか、値が範囲内かは判定しない（WH-01）。範囲・増減の幅の数値も持たない（WH-02）。

import type { Command, HudItem } from "../logic/commands";
import type { LimitRange, NavigationMode, ReportKind } from "../logic/events";
import { parseOrderValue, toOrderInputText } from "../logic/orderValue";
import type { ParsedOrderField } from "../logic/orderValue";
import { toDisplayText } from "../logic/values";
import type { DisplayText, ReportText } from "../logic/values";
import { ABSENT, findElement, isInProgress, toMissionPresence } from "./shared";
import type { HudElementId, MissionPresence, OrderSender, Subscriber } from "./shared";

const ITEMS = ["heading", "depth", "speed"] as const;

const FIELD_IDS = { heading: "in-heading", depth: "in-depth", speed: "in-speed" } as const satisfies Record<HudItem, HudElementId>;

const RANGE_IDS = { heading: "range-heading", depth: "range-depth", speed: "range-speed" } as const satisfies Record<HudItem, HudElementId>;

const ERROR_ID = "order-error" as const satisfies HudElementId;

type OrderButtonId = "btn-silent" | "btn-ping" | "btn-torpedo" | "btn-decoy" | "btn-uqc";

const BUTTON_IDS: readonly OrderButtonId[] = ["btn-silent", "btn-ping", "btn-torpedo", "btn-decoy", "btn-uqc"];

/**
 * ボタンの見えるラベル。説明（shortcutList の buttonLabel）と HUD のボタンの文字を、この 1 か所からずれないようにする。
 * index.html のボタンの文字も同じ表記にする（web-shell の担当）。
 */
const BUTTON_LABELS: Readonly<Record<OrderButtonId, DisplayText>> = {
  "btn-silent": toDisplayText("静粛航行"),
  "btn-ping": toDisplayText("ピン"),
  "btn-torpedo": toDisplayText("魚雷"),
  "btn-decoy": toDisplayText("デコイ"),
  "btn-uqc": toDisplayText("UQC 放送"),
};

/** ボタンが無い操作の表示。空欄にすると説明の列が欠けて見えるため、文字で書く（3.8.1）。 */
const NO_BUTTON: DisplayText = toDisplayText("なし");

/** 範囲の表示に付ける単位（WH-02。数値は NTF-01 から取る）。 */
const ITEM_UNITS: Readonly<Record<HudItem, DisplayText>> = {
  heading: toDisplayText("°"),
  depth: toDisplayText("m"),
  speed: toDisplayText("kt"),
};

const ITEM_NAMES: Readonly<Record<HudItem, DisplayText>> = {
  heading: toDisplayText("針路"),
  depth: toDisplayText("深度"),
  speed: toDisplayText("速力"),
};

const ALL_BLANK_MESSAGE = "下令できません。針路・深度・速力のどれかに数値を入れてください";

/**
 * 調整の報告 5 種（bridge.md 3.4）と、それを写す欄。kind で見分け、本文からは引かない（WH-05）。
 * ほかの kind は写さない。
 */
const ADJUSTMENT_ITEMS: Readonly<Partial<Record<ReportKind, HudItem>>> = {
  heading_adjusted: "heading",
  depth_adjusted: "depth",
  speed_adjusted: "speed",
  depth_limited: "depth",
  speed_capped: "speed",
};

/**
 * キー割り当ての表。物理キー（KeyboardEvent.code）で判定する（日本語入力中は key が Process になるため）。
 * T・V・U は web-hud が決めた割り当て（基本設計 4.2、要件 9.2 の 31）。
 */
const SHORTCUTS = [
  { code: "KeyA", label: "A", name: "針路を減らす", command: { kind: "adjust", item: "heading", direction: "decrease" }, buttonId: null },
  { code: "KeyD", label: "D", name: "針路を増やす", command: { kind: "adjust", item: "heading", direction: "increase" }, buttonId: null },
  { code: "KeyW", label: "W", name: "速力を増やす", command: { kind: "adjust", item: "speed", direction: "increase" }, buttonId: null },
  { code: "KeyS", label: "S", name: "速力を減らす", command: { kind: "adjust", item: "speed", direction: "decrease" }, buttonId: null },
  { code: "KeyQ", label: "Q", name: "深度を減らす", command: { kind: "adjust", item: "depth", direction: "decrease" }, buttonId: null },
  { code: "KeyE", label: "E", name: "深度を増やす", command: { kind: "adjust", item: "depth", direction: "increase" }, buttonId: null },
  { code: "Space", label: "Space", name: "アクティブソナーの発信", command: { kind: "ping" }, buttonId: "btn-ping" },
  { code: "KeyC", label: "C", name: "静粛航行の切り替え", command: { kind: "silent", enabled: true }, buttonId: "btn-silent" },
  { code: "KeyT", label: "T", name: "魚雷の発射", command: { kind: "fire_torpedo" }, buttonId: "btn-torpedo" },
  { code: "KeyV", label: "V", name: "デコイの展開", command: { kind: "deploy_decoy" }, buttonId: "btn-decoy" },
  { code: "KeyU", label: "U", name: "UQC 放送の開始", command: { kind: "start_broadcast" }, buttonId: "btn-uqc" },
] as const satisfies readonly ShortcutDefinition[];

interface ShortcutDefinition {
  readonly code: ShortcutCode;
  readonly label: ShortcutLabel;
  readonly name: ShortcutName;
  readonly command: Command;
  readonly buttonId: OrderButtonId | null;
}

type ShortcutCode = "KeyA" | "KeyD" | "KeyW" | "KeyS" | "KeyQ" | "KeyE" | "Space" | "KeyC" | "KeyT" | "KeyV" | "KeyU";
type ShortcutLabel = "A" | "D" | "W" | "S" | "Q" | "E" | "Space" | "C" | "T" | "V" | "U";
type ShortcutName =
  | "針路を減らす"
  | "針路を増やす"
  | "速力を増やす"
  | "速力を減らす"
  | "深度を減らす"
  | "深度を増やす"
  | "アクティブソナーの発信"
  | "静粛航行の切り替え"
  | "魚雷の発射"
  | "デコイの展開"
  | "UQC 放送の開始";

/** 操作の説明（AC-083）の元データ。増減の幅の数値を載せない（WH-02）。 */
export interface ShortcutRow {
  readonly code: ShortcutCode;
  readonly label: ShortcutLabel;
  readonly name: ShortcutName;
  readonly kind: Command["kind"];
  readonly buttonId: OrderButtonId | null;
  /** ボタンの見えるラベル。ボタンが無い操作は「なし」。 */
  readonly buttonLabel: DisplayText;
  /** 押しっぱなしの扱い。増減だけが繰り返し、ほかは 1 回の押下で 1 回だけ送る。 */
  readonly hold: "repeats" | "once";
}

function repeatOf(command: Command): ShortcutRow["hold"] {
  return command.kind === "adjust" ? "repeats" : "once";
}

export interface OrderInput {
  shortcutList(): readonly ShortcutRow[];
}

const BUTTON_COMMANDS: Readonly<Partial<Record<OrderButtonId, Command>>> = {
  "btn-ping": { kind: "ping" },
  "btn-torpedo": { kind: "fire_torpedo" },
  "btn-decoy": { kind: "deploy_decoy" },
  "btn-uqc": { kind: "start_broadcast" },
};

function isEditable(target: EventTarget | null) {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return true;
  const editable = target.getAttribute("contenteditable");
  return editable !== null && editable !== "false";
}

/** 範囲の表示（2.1.3 決定 1）。針路は上限を含まないので「以上・未満」で書く。 */
function rangeText(item: HudItem, range: LimitRange): DisplayText {
  const unit = ITEM_UNITS[item];
  return item === "heading"
    ? toDisplayText(`${range.min}${unit}以上${range.max}${unit}未満`)
    : toDisplayText(`${range.min}〜${range.max} ${unit}`);
}

/** 調整の欄（order-note）に積む 1 行。届いた順に並べる。 */
interface NoteRow {
  readonly item: HudItem;
  readonly text: ReportText;
}

export function createOrderInput(subscriber: Subscriber, sender: OrderSender): OrderInput {
  let mode: NavigationMode | null = null;
  let presence: MissionPresence = ABSENT;
  let notes: readonly NoteRow[] = [];
  /** 範囲（NTF-01）を受け取った欄。aria-describedby に範囲を結ぶかどうかに使う。 */
  const ranged: Set<HudItem> = new Set();
  /** 形式の不備（数値でない）の欄。範囲外の欄は入らない（値は受け付けられているため）。 */
  const invalid: Set<HudItem> = new Set();

  const form: HTMLFormElement | null = findElement<HTMLFormElement>("orders");
  const fields: Readonly<Record<HudItem, HTMLInputElement | null>> = {
    heading: findElement<HTMLInputElement>(FIELD_IDS.heading),
    depth: findElement<HTMLInputElement>(FIELD_IDS.depth),
    speed: findElement<HTMLInputElement>(FIELD_IDS.speed),
  };
  const rangeBoxes: Readonly<Record<HudItem, HTMLElement | null>> = {
    heading: findElement<HTMLElement>(RANGE_IDS.heading),
    depth: findElement<HTMLElement>(RANGE_IDS.depth),
    speed: findElement<HTMLElement>(RANGE_IDS.speed),
  };
  const buttonEntries: ReadonlyArray<readonly [OrderButtonId, HTMLButtonElement]> = BUTTON_IDS.flatMap((id) => {
    const b: HTMLButtonElement | null = findElement<HTMLButtonElement>(id);
    return b === null ? [] : [[id, b] as const];
  });
  const buttons: ReadonlyMap<OrderButtonId, HTMLButtonElement> = new Map(buttonEntries);
  const errorBox: HTMLElement | null = findElement<HTMLElement>(ERROR_ID);
  const noteBox: HTMLElement | null = findElement<HTMLElement>("order-note");

  // キーの表示をボタンに添える（3.6）。見えるラベルの文字はボタンの HTML に置く。
  for (const s of SHORTCUTS) {
    if (s.buttonId === null) continue;
    buttons.get(s.buttonId)?.setAttribute("aria-keyshortcuts", s.label);
  }

  /** 下令の送信の失敗は C-20 が扱う。ここでは何もしない。 */
  function send(command: Command): void {
    sender.send(command);
  }

  function silentCommand(): Command {
    // 最後に受け取った NTF-03 が静粛航行なら解除、それ以外は開始を送る（2.1 CMD-05）。
    return { kind: "silent", enabled: mode !== "silent" };
  }

  function applyEnabled(): void {
    const usable = isInProgress(presence);
    for (const [, b] of buttonEntries) b.disabled = !usable;
  }

  // 下令欄（2.1.1）
  function readField(item: HudItem): ParsedOrderField {
    const input: HTMLInputElement | null = fields[item];
    if (input === null) return { kind: "blank" };
    const text = toOrderInputText(input.value);
    // 17 文字以上は入力欄の maxlength を超えた値。数値として読めないものとして扱う。
    return text === null ? { kind: "not_numeric" } : parseOrderValue(text);
  }

  /** aria-describedby に、範囲と形式の不備の欄の ID を並べる（3.2、WCAG 3.3.2・3.3.1）。 */
  function syncDescribedBy(item: HudItem): void {
    const input: HTMLInputElement | null = fields[item];
    if (input === null) return;
    const ids: HudElementId[] = [];
    if (ranged.has(item)) ids.push(RANGE_IDS[item]);
    if (invalid.has(item)) ids.push(ERROR_ID);
    if (ids.length > 0) input.setAttribute("aria-describedby", ids.join(" "));
    else input.removeAttribute("aria-describedby");
  }

  function clearFieldFault(item: HudItem): void {
    if (!invalid.delete(item)) return;
    fields[item]?.removeAttribute("aria-invalid");
    syncDescribedBy(item);
    if (invalid.size === 0 && errorBox !== null) errorBox.textContent = "";
  }

  function showFormFaults(items: readonly HudItem[]): void {
    // 打たれた文字列は文言に写さない（WH-03）。
    if (errorBox !== null) {
      errorBox.textContent = `${items.map((i) => ITEM_NAMES[i]).join("・")}を数値として読めません。半角の数字で入れ直してください`;
    }
    for (const item of items) {
      invalid.add(item);
      fields[item]?.setAttribute("aria-invalid", "true");
      syncDescribedBy(item);
    }
  }

  function renderNotes(): void {
    if (noteBox === null) return;
    noteBox.replaceChildren(
      ...notes.map((row) => {
        const p: HTMLParagraphElement = document.createElement("p");
        p.textContent = row.text;
        return p;
      }),
    );
  }

  function clearNotes(): void {
    if (notes.length === 0) return;
    notes = [];
    renderNotes();
  }

  /** 任務の終わり・無くなったとき: 調整の知らせと、形式の不備（文言・aria-invalid・aria-describedby）を消す。 */
  function clearAllNotesAndFaults(): void {
    clearNotes();
    for (const item of [...invalid]) clearFieldFault(item);
    if (errorBox !== null) errorBox.textContent = "";
  }

  function clearNotesFor(item: HudItem): void {
    const next = notes.filter((row) => row.item !== item);
    if (next.length === notes.length) return;
    notes = next;
    renderNotes();
  }

  function submitOrders(): void {
    if (errorBox !== null) errorBox.textContent = "";
    for (const item of ITEMS) clearFieldFault(item);
    clearNotes();

    const parsed: ReadonlyArray<readonly [HudItem, ParsedOrderField]> = ITEMS.map((item) => [item, readField(item)] as const);
    if (parsed.every(([, p]) => p.kind === "blank")) {
      if (errorBox !== null) errorBox.textContent = ALL_BLANK_MESSAGE;
      send({ kind: "input_fault", fault: "all_blank", items: [...ITEMS] });
      return;
    }
    const bad: HudItem[] = [];
    for (const [item, p] of parsed) {
      if (p.kind === "number") send({ kind: item, value: p.value });
      else if (p.kind === "not_numeric") bad.push(item);
    }
    if (bad.length > 0) showFormFaults(bad);
    const [first, ...rest] = bad;
    if (first !== undefined) send({ kind: "input_fault", fault: "not_numeric", items: [first, ...rest] });
  }

  form?.addEventListener("submit", (e: Event) => {
    e.preventDefault();
    submitOrders();
  });

  // 欄を編集したら、その欄の調整の知らせと形式の不備を消す（2.1.3「消すとき」）。
  for (const item of ITEMS) {
    fields[item]?.addEventListener("input", () => {
      clearNotesFor(item);
      clearFieldFault(item);
    });
  }

  // ボタン
  for (const [id, button] of buttonEntries) {
    button.addEventListener("click", () => {
      send(id === "btn-silent" ? silentCommand() : (BUTTON_COMMANDS[id] ?? silentCommand()));
      // あとで押した Space が、そのボタンを押し直すことにならないようにする。
      button.blur();
    });
  }

  // キー（2.1.2）。同じ文書への購読を、下令欄が画面から消えた後に残さない。
  const bound: ReadonlyArray<HTMLElement | null> = [form, ...Object.values(fields), ...buttonEntries.map(([, b]) => b)];
  const anchors: readonly HTMLElement[] = bound.filter((e): e is HTMLElement => e !== null);
  function onKeyDown(ev: KeyboardEvent): void {
    if (anchors.length > 0 && !anchors.some((a) => a.isConnected)) {
      document.removeEventListener("keydown", onKeyDown);
      return;
    }
    if (!isInProgress(presence)) return;
    if (ev.ctrlKey || ev.altKey || ev.metaKey) return;
    const row = SHORTCUTS.find((s) => s.code === ev.code);
    if (row === undefined) return;
    if (isEditable(ev.target)) return;
    // ボタン上の Space は、ボタン本来の動作と二重に送らない。
    if (ev.target instanceof HTMLButtonElement && (ev.code === "Space" || ev.code === "Enter")) return;
    ev.preventDefault();
    if (ev.repeat && repeatOf(row.command) === "once") return;
    send(row.command.kind === "silent" ? silentCommand() : row.command);
  }
  document.addEventListener("keydown", onKeyDown);

  // 通知
  subscriber.subscribe("ready", (n) => {
    for (const item of ITEMS) {
      const input: HTMLInputElement | null = fields[item];
      const range: LimitRange | undefined = n.limits[item];
      if (input === null || range === undefined) continue;
      // min・max は補助として付けるだけで、超えても送れる（WH-01）。数値は NTF-01 から取り、ここには書かない（WH-02）。
      input.setAttribute("min", String(range.min));
      input.setAttribute("max", String(range.max));
      // 値を入れるとプレースホルダーは消え、コントラストも落ちるので、範囲は欄の横の HTML に出す（2.1.3 決定 1）。
      const box: HTMLElement | null = rangeBoxes[item];
      if (box !== null) box.textContent = rangeText(item, range);
      ranged.add(item);
      syncDescribedBy(item);
    }
  });
  // 範囲の判定はコアのまま。コアの調整の報告を欄の近くの調整の欄に写すだけ（2.1.3 決定 2）。
  subscriber.subscribe("crew", (n) => {
    const item: HudItem | undefined = ADJUSTMENT_ITEMS[n.kind];
    if (item === undefined) return;
    notes = [...notes, { item, text: n.text }];
    renderNotes();
  });
  subscriber.subscribe("mode", (n) => {
    if (n.mode !== "normal" && n.mode !== "silent") return;
    mode = n.mode;
    buttons.get("btn-silent")?.setAttribute("aria-pressed", String(mode === "silent"));
  });
  subscriber.subscribe("mission_state", (n) => {
    const next: MissionPresence | null = toMissionPresence(n);
    if (next === null) return;
    presence = next;
    applyEnabled();
    // 任務が終わった（ended）か無くなった（null）ときだけ、調整の知らせと形式の不備を消す（2.1.3「消すとき」）。
    // 一時停止と再開では消さない。
    if (presence.kind === "absent" || presence.phase === "ended") clearAllNotesAndFaults();
  });
  applyEnabled();

  return {
    shortcutList(): readonly ShortcutRow[] {
      return SHORTCUTS.map(
        (s): ShortcutRow => ({
          code: s.code,
          label: s.label,
          name: s.name,
          kind: s.command.kind,
          buttonId: s.buttonId,
          buttonLabel: s.buttonId === null ? NO_BUTTON : BUTTON_LABELS[s.buttonId],
          hold: repeatOf(s.command),
        }),
      );
    },
  };
}
