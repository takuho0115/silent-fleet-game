// C-22 下令の入力。下令欄・ボタン・キーを下令（CMD）にして送る（web-hud 2.1、3.2）。
// 下令を受け付けてよいか、値が範囲内かは判定しない（WH-01）。範囲・増減の幅の数値も持たない（WH-02）。

import type { Command, HudItem } from "../logic/commands";
import type { NavigationMode } from "../logic/events";
import { parseOrderValue, toOrderInputText } from "../logic/orderValue";
import type { ParsedOrderField } from "../logic/orderValue";
import type { LimitRange } from "../logic/events";
import { ABSENT, findElement, isInProgress, toMissionPresence } from "./shared";
import type { HudElementId, MissionPresence, OrderSender, Subscriber } from "./shared";

const ITEMS = ["heading", "depth", "speed"] as const;

const FIELD_IDS = { heading: "in-heading", depth: "in-depth", speed: "in-speed" } as const satisfies Record<HudItem, HudElementId>;

const BUTTON_IDS = ["btn-silent", "btn-ping", "btn-torpedo", "btn-decoy", "btn-uqc"] as const;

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
  readonly buttonId: HudElementId | null;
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
  readonly buttonId: HudElementId | null;
  /** 押しっぱなしの扱い。増減だけが繰り返し、ほかは 1 回の押下で 1 回だけ送る。 */
  readonly hold: "repeats" | "once";
}

function repeatOf(command: Command): ShortcutRow["hold"] {
  return command.kind === "adjust" ? "repeats" : "once";
}

export interface OrderInput {
  shortcutList(): readonly ShortcutRow[];
}

const BUTTON_COMMANDS: Readonly<Partial<Record<HudElementId, Command>>> = {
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

export function createOrderInput(subscriber: Subscriber, sender: OrderSender): OrderInput {
  let mode: NavigationMode | null = null;
  let presence: MissionPresence = ABSENT;

  const form: HTMLFormElement | null = findElement<HTMLFormElement>("orders");
  const fields: Readonly<Record<HudItem, HTMLInputElement | null>> = {
    heading: findElement<HTMLInputElement>(FIELD_IDS.heading),
    depth: findElement<HTMLInputElement>(FIELD_IDS.depth),
    speed: findElement<HTMLInputElement>(FIELD_IDS.speed),
  };
  const buttons: Readonly<Partial<Record<HudElementId, HTMLButtonElement>>> = Object.fromEntries(
    BUTTON_IDS.flatMap((id) => {
      const b: HTMLButtonElement | null = findElement<HTMLButtonElement>(id);
      return b === null ? [] : [[id, b] as const];
    }),
  );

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
    for (const b of Object.values(buttons)) b.disabled = !usable;
  }

  // 下令欄（2.1.1）
  function readField(item: HudItem): ParsedOrderField {
    const input: HTMLInputElement | null = fields[item];
    if (input === null) return { kind: "blank" };
    const text = toOrderInputText(input.value);
    // 17 文字以上は入力欄の maxlength を超えた値。数値として読めないものとして扱う。
    return text === null ? { kind: "not_numeric" } : parseOrderValue(text);
  }

  function submitOrders(): void {
    const parsed: ReadonlyArray<readonly [HudItem, ParsedOrderField]> = ITEMS.map((item) => [item, readField(item)] as const);
    if (parsed.every(([, p]) => p.kind === "blank")) {
      send({ kind: "input_fault", fault: "all_blank", items: [...ITEMS] });
      return;
    }
    const bad: HudItem[] = [];
    for (const [item, p] of parsed) {
      if (p.kind === "number") send({ kind: item, value: p.value });
      else if (p.kind === "not_numeric") bad.push(item);
    }
    const [first, ...rest] = bad;
    if (first !== undefined) send({ kind: "input_fault", fault: "not_numeric", items: [first, ...rest] });
  }

  form?.addEventListener("submit", (e: Event) => {
    e.preventDefault();
    submitOrders();
  });

  // ボタン
  for (const [id, button] of Object.entries(buttons) as ReadonlyArray<readonly [HudElementId, HTMLButtonElement]>) {
    button.addEventListener("click", () => {
      send(id === "btn-silent" ? silentCommand() : (BUTTON_COMMANDS[id] ?? silentCommand()));
      // あとで押した Space が、そのボタンを押し直すことにならないようにする。
      button.blur();
    });
  }

  // キー（2.1.2）。同じ文書への購読を、下令欄が画面から消えた後に残さない。
  const bound: ReadonlyArray<HTMLElement | null> = [form, ...Object.values(fields), ...Object.values(buttons)];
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
      input.setAttribute("min", String(range.min));
      input.setAttribute("max", String(range.max));
    }
  });
  subscriber.subscribe("mode", (n) => {
    if (n.mode !== "normal" && n.mode !== "silent") return;
    mode = n.mode;
    buttons["btn-silent"]?.setAttribute("aria-pressed", String(mode === "silent"));
  });
  subscriber.subscribe("mission_state", (n) => {
    const next: MissionPresence | null = toMissionPresence(n);
    if (next === null) return;
    presence = next;
    applyEnabled();
  });
  applyEnabled();

  return {
    shortcutList(): readonly ShortcutRow[] {
      return SHORTCUTS.map(
        (s): ShortcutRow => ({ code: s.code, label: s.label, name: s.name, kind: s.command.kind, buttonId: s.buttonId, hold: repeatOf(s.command) }),
      );
    },
  };
}
