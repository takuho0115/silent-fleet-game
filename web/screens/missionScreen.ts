// C-21 任務の画面。導入・海域の選択・任務の目的・一時停止・結果・コア停止の表示と、画面の操作が送る下令（web-shell 2.2）。
// 画面は NTF-07 の到着だけで切り替える。CMD を送っても先に切り替えない（コアとブラウザの状態をずらさないため）。

import type { BridgeClient, MissionResultNotification, TacticTag } from "../logic/events";
import { formatDuration } from "../logic/format";
import type { AudioOutcome, CoreStatus, MissionMirror, OpenState, Screen, Selectability } from "../logic/types";
import type { AreaId, DisplayText } from "../logic/values";
import { toDisplayText } from "../logic/values";
import type { ShortcutRow } from "../hud/orderInput";

/** 画面の見た目の class（CSS の名前の一覧。自由な文字列を入れない）。 */
type CssClass =
  | "primary"
  | "danger"
  | "dim"
  | "notice"
  | "screen-card"
  | "area-list"
  | "area-name"
  | "result"
  | "outcome success"
  | "outcome failure"
  | "mission-bar"
  | "confirm"
  | "shortcut-table";

/** C-22 の操作の行のうち、画面に出す欄。kind（内部の識別子）は含めない（2.2.4）。 */
export type ShortcutLine = Pick<ShortcutRow, "code" | "name" | "label" | "buttonLabel">;

export interface MissionScreenDeps {
  readonly client: Pick<BridgeClient, "subscribe" | "send" | "coreStatus" | "getDefinitions">;
  readonly root: HTMLElement;
  reload(): void;
  shortcuts(): readonly ShortcutLine[];
}

export type ConfirmFocus = "continue" | "abandon";

export interface AreaChoice {
  readonly id: AreaId;
  readonly name: DisplayText;
  readonly selectable: Selectability;
}

export interface ResultView {
  readonly outcome: "success" | "failure" | null;
}

export type ScreenAction = "back_to_select" | "pause" | "resume" | "launch" | "back" | "retry" | "enter" | "select_area";

export interface MissionScreen {
  enter(): void;
  onEnter(listener: () => void): void;
  recordAudioStart(outcome: AudioOutcome): void;
  selectArea(id: AreaId): void;
  launch(): void;
  back(): void;
  pause(): void;
  resume(): void;
  retry(): void;
  backToSelect(): void;
  dismiss(): void;
  confirmAbandon(): void;
  readonly currentScreen: Screen;
  /** 導入画面（SCR-001）。closed は閉じたあと。 */
  readonly introClosed: OpenState;
  readonly selectedArea: AreaId | null;
  /** 放棄の確認ダイアログ。 */
  readonly confirmOpen: OpenState;
  readonly confirmFocus: ConfirmFocus | null;
  readonly areaChoices: readonly AreaChoice[];
  readonly areaListMessage: DisplayText | null;
  readonly resultView: ResultView;
  readonly visibleActions: readonly ScreenAction[];
}

export interface ScreenInput {
  readonly introClosed: OpenState;
  readonly mission: MissionMirror;
  readonly selectedArea: AreaId | null;
  readonly core: CoreStatus;
}

/** 決定表（2.2.1）。上から順に当てはめる。 */
export function decideScreen(input: ScreenInput): Screen {
  if (input.introClosed === "open") return "SCR-001";
  if (input.core === "stopped") return "core_stopped";
  switch (input.mission) {
    case "ended":
      return "SCR-004";
    case "paused":
      return "paused_overlay";
    case "running":
      return "none";
    case "none":
    case "unreceived":
      return input.selectedArea === null ? "SCR-002" : "SCR-005";
  }
}

const TACTIC_NAMES: Readonly<Record<TacticTag, DisplayText>> = {
  silent_running: toDisplayText("静粛航行"),
  thermocline: toDisplayText("サーモクライン"),
  baffle: toDisplayText("バッフル"),
  acoustic_camouflage: toDisplayText("音響カモフラージュ"),
  decoy: toDisplayText("デコイ"),
  backside_illumination: toDisplayText("背後からのアクティブソナー照射"),
  uqc_broadcast: toDisplayText("UQC 放送"),
};

const AREA_LIST_MISSING: DisplayText = toDisplayText("海域の一覧を取得できていません");
const CORE_STOPPED_TEXT: DisplayText = toDisplayText("任務を続けられません");
const CONFIRM_TEXT: DisplayText = toDisplayText("任務を放棄して海域の選択へ戻りますか");
/** ボタンが無い操作の表示（C-22 の「なし」を画面では文字で書く。3.8.1）。 */
const NO_BUTTON_RAW: DisplayText = toDisplayText("なし");
const NO_BUTTON_CELL: DisplayText = toDisplayText("なし（キーのみ）");

type ResultMirror = Pick<MissionResultNotification, "outcome" | "elapsedSeconds" | "tacticsUsed">;

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text?: DisplayText, className?: CssClass): HTMLElementTagNameMap[K] {
  const el: HTMLElementTagNameMap[K] = document.createElement(tag);
  if (text !== undefined) el.textContent = text;
  if (className !== undefined) el.className = className;
  return el;
}

export function createMissionScreen(deps: MissionScreenDeps): MissionScreen {
  let introClosed: OpenState = "open";
  let selectedArea: AreaId | null = null;
  let mission: MissionMirror = "unreceived";
  let core: CoreStatus = "running";
  let result: ResultMirror | null = null;
  let confirmOpen: OpenState = "closed";
  let dialogWasOpen: OpenState = "closed";
  /** 開いている放棄の確認の入れ物。Tab をこの中に閉じ込めるのに使う（2.2.7）。 */
  let dialogEl: HTMLElement | null = null;
  let openerLabel: DisplayText = toDisplayText("");
  let shownScreen: Screen | null = null;
  const enterListeners: Array<() => void> = [];

  const areas = (): readonly AreaChoice[] =>
    (deps.client.getDefinitions()?.areas ?? []).map((a): AreaChoice => ({ id: a.id, name: toDisplayText(a.name), selectable: "selectable" }));

  const send = (command: Parameters<MissionScreenDeps["client"]["send"]>[0]): void => {
    deps.client.send(command);
  };

  const current = (): Screen => decideScreen({ introClosed, mission, selectedArea, core });

  function actionsOf(screen: Screen): readonly ScreenAction[] {
    switch (screen) {
      case "SCR-001":
        return ["enter"];
      case "core_stopped":
        return ["back_to_select"];
      case "SCR-002":
        return ["select_area"];
      case "SCR-005":
        return ["launch", "back"];
      case "none":
        return ["pause", "back_to_select"];
      case "paused_overlay":
        return ["resume", "back_to_select"];
      case "SCR-004":
        return ["retry", "back_to_select"];
    }
  }

  // ---- 描画 ----
  function button(label: DisplayText, onClick: () => void, className?: CssClass): HTMLButtonElement {
    const b: HTMLButtonElement = element("button", label, className);
    b.type = "button";
    b.addEventListener("click", onClick);
    return b;
  }

  function card(title: DisplayText, ...children: HTMLElement[]): HTMLElement {
    const section: HTMLElement = element("section", undefined, "screen-card");
    section.setAttribute("aria-label", title);
    const h: HTMLHeadingElement = element("h2", title);
    section.append(h, ...children);
    return section;
  }

  /** 操作の説明の表（2.2.4、web-hud 3.8.1）。列は操作・キー・ボタン。値はすべて textContent で入れる。 */
  function shortcutTable(): HTMLElement {
    const table: HTMLTableElement = element("table", undefined, "shortcut-table");
    const head: HTMLTableRowElement = element("tr");
    for (const title of ["操作", "キー", "ボタン"]) head.append(element("th", toDisplayText(title)));
    const thead: HTMLTableSectionElement = element("thead");
    thead.append(head);
    const tbody: HTMLTableSectionElement = element("tbody");
    for (const line of deps.shortcuts()) {
      const row: HTMLTableRowElement = element("tr");
      const keyCell: HTMLElement = element("kbd", toDisplayText(line.label));
      const buttonCell: DisplayText = line.buttonLabel === NO_BUTTON_RAW ? NO_BUTTON_CELL : line.buttonLabel;
      row.append(element("td", toDisplayText(line.name)), element("td"), element("td", buttonCell));
      row.children[1]?.append(keyCell);
      tbody.append(row);
    }
    table.append(thead, tbody);
    return table;
  }

  function resultBody(): HTMLElement {
    const body: HTMLElement = element("div", undefined, "result");
    if (result === null) return body;
    const outcomeClass: CssClass = result.outcome === "success" ? "outcome success" : "outcome failure";
    const outcome: HTMLElement = element("p", toDisplayText(result.outcome === "success" ? "任務成功" : "任務失敗"), outcomeClass);
    const time: HTMLElement = element("p", toDisplayText(`所要時間 ${formatDuration(result.elapsedSeconds)}`));
    const names: readonly DisplayText[] = result.tacticsUsed.map((t: TacticTag): DisplayText => TACTIC_NAMES[t]);
    const tactics: HTMLElement = element("p", toDisplayText(`使った戦術 ${names.length === 0 ? "なし" : names.join("、")}`));
    body.append(outcome, time, tactics);
    return body;
  }

  function build(screen: Screen): HTMLElement | null {
    switch (screen) {
      case "SCR-001": {
        const start: HTMLButtonElement = button(toDisplayText("発令所に入る"), () => api.enter(), "primary");
        return card(toDisplayText("SILENT FLEET: YAMATO"), element("p", toDisplayText("音を出すために、最初に一度クリックしてください。")), start);
      }
      case "core_stopped":
        return card(CORE_STOPPED_TEXT, button(toDisplayText("海域の選択へ戻る"), () => api.backToSelect(), "primary"));
      case "SCR-002": {
        const choices: readonly AreaChoice[] = areas();
        const title: DisplayText = toDisplayText("海域の選択");
        if (choices.length === 0) return withFocusableHeading(card(title, element("p", AREA_LIST_MISSING, "notice")));
        const list: HTMLElement = element("div", undefined, "area-list");
        for (const c of choices) list.append(button(c.name, () => api.selectArea(c.id)));
        return withFocusableHeading(card(title, list, element("h3", toDisplayText("操作")), shortcutTable()));
      }
      case "SCR-005": {
        const area = deps.client.getDefinitions()?.areas.find((a) => a.id === selectedArea);
        if (area === undefined) return card(toDisplayText("任務の目的"), button(toDisplayText("戻る"), () => api.back()));
        return actionsCard(toDisplayText(area.name), toDisplayText(area.objective));
      }
      case "none": {
        const bar: HTMLElement = element("div", undefined, "mission-bar");
        bar.append(button(toDisplayText("一時停止"), () => api.pause()), button(toDisplayText("海域の選択へ戻る"), () => api.backToSelect()));
        return bar;
      }
      case "paused_overlay":
        return card(
          toDisplayText("一時停止中"),
          button(toDisplayText("再開"), () => api.resume(), "primary"),
          button(toDisplayText("海域の選択へ戻る"), () => api.backToSelect()),
        );
      case "SCR-004":
        return card(
          toDisplayText("任務結果"),
          resultBody(),
          button(toDisplayText("再挑戦"), () => api.retry(), "primary"),
          button(toDisplayText("海域の選択へ戻る"), () => api.backToSelect()),
        );
    }
  }

  /** 画面が切り替わった直後に、スクリプトから見出しへフォーカスできるようにする（2.2.7）。 */
  function withFocusableHeading(view: HTMLElement): HTMLElement {
    view.querySelector("h2")?.setAttribute("tabindex", "-1");
    return view;
  }

  function actionsCard(name: DisplayText, objective: DisplayText): HTMLElement {
    return card(
      toDisplayText("任務の目的"),
      element("p", name, "area-name"),
      element("p", objective),
      button(toDisplayText("出撃"), () => api.launch(), "primary"),
      button(toDisplayText("戻る"), () => api.back()),
    );
  }

  function confirmDialog(): HTMLElement {
    const dialog: HTMLElement = element("div", undefined, "confirm");
    dialog.setAttribute("role", "alertdialog");
    dialog.setAttribute("aria-modal", "true");
    dialog.setAttribute("aria-label", CONFIRM_TEXT);
    const keep: HTMLButtonElement = button(toDisplayText("続ける"), () => api.dismiss(), "primary");
    keep.dataset["initialFocus"] = "true";
    dialog.append(element("p", CONFIRM_TEXT), keep, button(toDisplayText("放棄する"), () => api.confirmAbandon(), "danger"));
    return dialog;
  }

  /** フォーカスの移し先の hud-root。無い・隠れているときは何もしない（2.2.7）。 */
  function focusHud(): void {
    const hud: HTMLElement | null = deps.root.ownerDocument.getElementById("hud-root");
    if (hud === null || hud.hasAttribute("hidden")) return;
    hud.focus();
  }

  /** 表示が変わった直後の 1 回だけフォーカスを動かす（2.2.7）。 */
  function moveFocus(screen: Screen, view: HTMLElement | null): void {
    if (confirmOpen === "open") return;
    if (screen === "none") {
      focusHud();
      return;
    }
    if (screen === "SCR-002") {
      view?.querySelector<HTMLElement>("h2[tabindex='-1']")?.focus();
      return;
    }
    view?.querySelector<HTMLButtonElement>("button")?.focus();
  }

  function render(): void {
    // 再描画でフォーカスが消える前に、ダイアログを開いた操作のボタンを控える
    if (confirmOpen === "open" && dialogWasOpen === "closed") {
      openerLabel = toDisplayText(deps.root.ownerDocument.activeElement?.textContent ?? "");
    }
    const screen: Screen = current();
    const changed = shownScreen !== screen;
    const view: HTMLElement | null = build(screen);
    deps.root.replaceChildren(...(view === null ? [] : [view]));
    deps.root.dataset["screen"] = screen;
    // 入場と確認のダイアログが開いている間は、背後の HUD を操作不可にする（2.2.7）
    deps.root.ownerDocument.getElementById("hud-root")?.toggleAttribute("inert", introClosed === "open" || confirmOpen === "open");
    // 確認の間は、背後の一時停止・海域の選択へ戻るなども操作不可にする
    view?.toggleAttribute("inert", confirmOpen === "open");
    if (changed) moveFocus(screen, view);
    shownScreen = screen;
    if (confirmOpen === "closed" && dialogWasOpen === "open" && !changed) {
      // 確認を閉じたとき。進行中は hud-root へ、一時停止中などは押した元のボタンへ戻す
      if (screen === "none") {
        focusHud();
      } else {
        const buttons: HTMLButtonElement[] = [...deps.root.querySelectorAll<HTMLButtonElement>("button")];
        (buttons.find((b) => b.textContent === openerLabel) ?? buttons[0])?.focus();
      }
    }
    dialogWasOpen = confirmOpen;
    dialogEl = null;
    if (confirmOpen === "open") {
      const dialog: HTMLElement = confirmDialog();
      dialogEl = dialog;
      deps.root.append(dialog);
      dialog.querySelector<HTMLButtonElement>("[data-initial-focus]")?.focus();
    }
  }

  // ---- 購読 ----
  deps.client.subscribe("ready", () => render());
  deps.client.subscribe("mission_result", (n) => {
    result = { outcome: n.outcome, elapsedSeconds: n.elapsedSeconds, tacticsUsed: n.tacticsUsed };
    render();
  });
  deps.client.subscribe("mission_state", (n) => {
    const state = n.state;
    if (state === null) {
      mission = "none";
      selectedArea = null;
      result = null;
    } else if (state === "in_progress") {
      mission = "running";
      selectedArea = null;
      result = null;
    } else {
      mission = state === "paused" ? "paused" : "ended";
    }
    if (state === null || state === "ended") confirmOpen = "closed";
    render();
    // 出撃の直後にタブが隠れ、NTF-07 より前に隠れる通知が済んでいた場合の取りこぼしを防ぐ（2.2.3）
    if (state === "in_progress" && document.hidden) send({ kind: "pause", trigger: "tab_hidden" });
  });
  deps.client.coreStatus((status: CoreStatus) => {
    if (status === "stopped") {
      core = "stopped";
      confirmOpen = "closed";
      render();
    }
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden && mission === "running") send({ kind: "pause", trigger: "tab_hidden" });
  });
  /** 入場と確認のダイアログが開いている間、Tab はダイアログの中の操作だけを順に巡る（2.2.7。背景へ出さない）。 */
  function trapTab(ev: KeyboardEvent): void {
    const container: HTMLElement | null = confirmOpen === "open" ? dialogEl : introClosed === "open" ? deps.root : null;
    if (container === null) return;
    ev.preventDefault();
    const items: HTMLButtonElement[] = [...container.querySelectorAll<HTMLButtonElement>("button")];
    if (items.length === 0) return;
    const active: Element | null = document.activeElement;
    const at = items.findIndex((b: HTMLButtonElement) => b === active);
    const last = items.length - 1;
    const next = ev.shiftKey ? (at <= 0 ? last : at - 1) : at < 0 || at === last ? 0 : at + 1;
    items[next]?.focus();
  }

  document.addEventListener("keydown", (ev: KeyboardEvent) => {
    if (ev.key === "Tab") {
      trapTab(ev);
      return;
    }
    if (confirmOpen === "closed" || (ev.key !== "Escape" && ev.code !== "Escape")) return;
    ev.preventDefault();
    api.dismiss();
  });

  const api: MissionScreen = {
    enter(): void {
      if (introClosed === "closed") return;
      introClosed = "closed";
      // 音の開始の失敗で導入画面を閉じる処理を止めない（AC-008）。購読者は押された同じ呼び出しの中で呼ぶ
      for (const l of [...enterListeners]) {
        try {
          l();
        } catch {
          // 購読者の例外は画面の進行に影響させない
        }
      }
      render();
    },
    onEnter(listener: () => void): void {
      enterListeners.push(listener);
    },
    recordAudioStart(_outcome: AudioOutcome): void {
      // EV-01 は定義だけで記録の関数を置かない（U-15）
    },
    selectArea(id: AreaId): void {
      if (!areas().some((a: AreaChoice) => a.id === id)) return;
      selectedArea = id;
      render();
    },
    launch(): void {
      if (selectedArea !== null) send({ kind: "sortie", areaId: selectedArea });
    },
    back(): void {
      selectedArea = null;
      render();
    },
    pause(): void {
      send({ kind: "pause", trigger: "requested" });
    },
    resume(): void {
      send({ kind: "resume" });
    },
    retry(): void {
      send({ kind: "retry" });
    },
    backToSelect(): void {
      if (core === "stopped") {
        deps.reload();
        return;
      }
      if (mission === "running" || mission === "paused") {
        confirmOpen = "open";
        render();
        return;
      }
      if (mission === "ended") send({ kind: "return_to_selection" });
    },
    dismiss(): void {
      if (confirmOpen === "closed") return;
      confirmOpen = "closed";
      render();
    },
    confirmAbandon(): void {
      if (confirmOpen === "closed") return;
      confirmOpen = "closed";
      send({ kind: "return_to_selection" });
      render();
    },
    get currentScreen(): Screen {
      return current();
    },
    get introClosed(): OpenState {
      return introClosed;
    },
    get selectedArea(): AreaId | null {
      return selectedArea;
    },
    get confirmOpen(): OpenState {
      return confirmOpen;
    },
    get confirmFocus(): ConfirmFocus | null {
      return confirmOpen === "open" ? "continue" : null;
    },
    get areaChoices(): readonly AreaChoice[] {
      return areas();
    },
    get areaListMessage(): DisplayText | null {
      return deps.client.getDefinitions() === null ? AREA_LIST_MISSING : null;
    },
    get resultView(): ResultView {
      return { outcome: result === null ? null : result.outcome };
    },
    get visibleActions(): readonly ScreenAction[] {
      return actionsOf(current());
    },
  };

  render();
  return api;
}
