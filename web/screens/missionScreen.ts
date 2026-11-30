// C-21 任務の画面。導入・海域の選択・任務の目的・一時停止・結果・コア停止の表示と、画面の操作が送る下令（web-shell 2.2）。
// 画面は NTF-07 の到着だけで切り替える。CMD を送っても先に切り替えない（コアとブラウザの状態をずらさないため）。

import type { BridgeClient, MissionResultNotification, TacticTag } from "../logic/events";
import { formatDuration } from "../logic/format";
import type { CoreStatus, MissionMirror, Screen } from "../logic/types";
import type { AudioOutcome } from "../logic/types";
import type { AreaId } from "../logic/values";

/** 画面に出す文字列。 */
export type UiText = string; // primitive-ok: 型定義に 画面の文言の型が無い
/** 画面の状態を表す真偽。 */
export type UiFlag = boolean; // primitive-ok: 型定義に 画面の開閉の真偽の型が無い

export interface ShortcutLine {
  readonly code: UiText;
  readonly label: UiText;
  readonly kind: UiText;
}

export interface MissionScreenDeps {
  readonly client: Pick<BridgeClient, "subscribe" | "send" | "coreStatus" | "getDefinitions">;
  readonly root: HTMLElement;
  reload(): void;
  shortcuts(): readonly ShortcutLine[];
}

export type ConfirmFocus = "continue" | "abandon";

export interface AreaChoice {
  readonly id: AreaId;
  readonly name: UiText;
  readonly selectable: UiFlag;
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
  readonly introClosed: UiFlag;
  readonly selectedArea: AreaId | null;
  readonly confirmOpen: UiFlag;
  readonly confirmFocus: ConfirmFocus | null;
  readonly areaChoices: readonly AreaChoice[];
  readonly areaListMessage: UiText | null;
  readonly resultView: ResultView;
  readonly visibleActions: readonly ScreenAction[];
}

export interface ScreenInput {
  readonly introClosed: UiFlag;
  readonly mission: MissionMirror;
  readonly selectedArea: AreaId | null;
  readonly core: CoreStatus;
}

/** 決定表（2.2.1）。上から順に当てはめる。 */
export function decideScreen(input: ScreenInput): Screen {
  if (!input.introClosed) return "SCR-001";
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

const TACTIC_NAMES: Readonly<Record<TacticTag, UiText>> = {
  silent_running: "静粛航行",
  thermocline: "サーモクライン",
  baffle: "バッフル",
  acoustic_camouflage: "音響カモフラージュ",
  decoy: "デコイ",
  backside_illumination: "背後からのアクティブソナー照射",
  uqc_broadcast: "UQC 放送",
};

const AREA_LIST_MISSING: UiText = "海域の一覧を取得できていません";
const CORE_STOPPED_TEXT: UiText = "任務を続けられません";
const CONFIRM_TEXT: UiText = "任務を放棄して海域の選択へ戻りますか";

type ResultMirror = Pick<MissionResultNotification, "outcome" | "elapsedSeconds" | "tacticsUsed">;

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text?: UiText, className?: UiText): HTMLElementTagNameMap[K] {
  const el: HTMLElementTagNameMap[K] = document.createElement(tag);
  if (text !== undefined) el.textContent = text;
  if (className !== undefined) el.className = className;
  return el;
}

export function createMissionScreen(deps: MissionScreenDeps): MissionScreen {
  let introClosed: UiFlag = false;
  let selectedArea: AreaId | null = null;
  let mission: MissionMirror = "unreceived";
  let core: CoreStatus = "running";
  let result: ResultMirror | null = null;
  let confirmOpen: UiFlag = false;
  const enterListeners: Array<() => void> = [];

  const areas = (): readonly AreaChoice[] =>
    (deps.client.getDefinitions()?.areas ?? []).map((a): AreaChoice => ({ id: a.id, name: a.name, selectable: true }));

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
  function button(label: UiText, onClick: () => void, className?: UiText): HTMLButtonElement {
    const b: HTMLButtonElement = element("button", label, className);
    b.type = "button";
    b.addEventListener("click", onClick);
    return b;
  }

  function card(title: UiText, ...children: HTMLElement[]): HTMLElement {
    const section: HTMLElement = element("section", undefined, "screen-card");
    section.setAttribute("aria-label", title);
    const h: HTMLHeadingElement = element("h2", title);
    section.append(h, ...children);
    return section;
  }

  function shortcutList(): HTMLElement {
    const list: HTMLUListElement = element("ul", undefined, "shortcut-list");
    for (const line of deps.shortcuts()) {
      const li: HTMLLIElement = element("li");
      li.append(element("kbd", line.label), element("span", ` ${line.kind}`, "dim"));
      list.append(li);
    }
    return list;
  }

  function resultBody(): HTMLElement {
    const body: HTMLElement = element("div", undefined, "result");
    if (result === null) return body;
    const outcome: HTMLElement = element("p", result.outcome === "success" ? "任務成功" : "任務失敗", `outcome ${result.outcome}`);
    const time: HTMLElement = element("p", `所要時間 ${formatDuration(result.elapsedSeconds)}`);
    const names: readonly UiText[] = result.tacticsUsed.map((t: TacticTag): UiText => TACTIC_NAMES[t]);
    const tactics: HTMLElement = element("p", `使った戦術 ${names.length === 0 ? "なし" : names.join("、")}`);
    body.append(outcome, time, tactics);
    return body;
  }

  function build(screen: Screen): HTMLElement | null {
    switch (screen) {
      case "SCR-001": {
        const start: HTMLButtonElement = button("発令所に入る", () => api.enter(), "primary");
        return card("SILENT FLEET: YAMATO", element("p", "音を出すために、最初に一度クリックしてください。"), start);
      }
      case "core_stopped":
        return card(CORE_STOPPED_TEXT, button("海域の選択へ戻る", () => api.backToSelect(), "primary"));
      case "SCR-002": {
        const choices: readonly AreaChoice[] = areas();
        if (choices.length === 0) return card("海域の選択", element("p", AREA_LIST_MISSING, "notice"));
        const list: HTMLElement = element("div", undefined, "area-list");
        for (const c of choices) list.append(button(c.name, () => api.selectArea(c.id)));
        return card("海域の選択", list, element("h3", "操作"), shortcutList());
      }
      case "SCR-005": {
        const area = deps.client.getDefinitions()?.areas.find((a) => a.id === selectedArea);
        if (area === undefined) return card("任務の目的", button("戻る", () => api.back()));
        return actionsCard(area.name, area.objective);
      }
      case "none": {
        const bar: HTMLElement = element("div", undefined, "mission-bar");
        bar.append(button("一時停止", () => api.pause()), button("海域の選択へ戻る", () => api.backToSelect()));
        return bar;
      }
      case "paused_overlay":
        return card("一時停止中", button("再開", () => api.resume(), "primary"), button("海域の選択へ戻る", () => api.backToSelect()));
      case "SCR-004":
        return card("任務結果", resultBody(), button("再挑戦", () => api.retry(), "primary"), button("海域の選択へ戻る", () => api.backToSelect()));
    }
  }

  function actionsCard(name: UiText, objective: UiText): HTMLElement {
    return card(
      "任務の目的",
      element("p", name, "area-name"),
      element("p", objective),
      button("出撃", () => api.launch(), "primary"),
      button("戻る", () => api.back()),
    );
  }

  function confirmDialog(): HTMLElement {
    const dialog: HTMLElement = element("div", undefined, "confirm");
    dialog.setAttribute("role", "alertdialog");
    dialog.setAttribute("aria-modal", "true");
    dialog.setAttribute("aria-label", CONFIRM_TEXT);
    const keep: HTMLButtonElement = button("続ける", () => api.dismiss(), "primary");
    keep.dataset["initialFocus"] = "true";
    dialog.append(element("p", CONFIRM_TEXT), keep, button("放棄する", () => api.confirmAbandon(), "danger"));
    return dialog;
  }

  function render(): void {
    const screen: Screen = current();
    const view: HTMLElement | null = build(screen);
    deps.root.replaceChildren(...(view === null ? [] : [view]));
    deps.root.dataset["screen"] = screen;
    if (confirmOpen) {
      const dialog: HTMLElement = confirmDialog();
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
    if (state === null || state === "ended") confirmOpen = false;
    render();
    // 出撃の直後にタブが隠れ、NTF-07 より前に隠れる通知が済んでいた場合の取りこぼしを防ぐ（2.2.3）
    if (state === "in_progress" && document.hidden) send({ kind: "pause", trigger: "tab_hidden" });
  });
  deps.client.coreStatus((status: CoreStatus) => {
    if (status === "stopped") {
      core = "stopped";
      confirmOpen = false;
      render();
    }
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden && mission === "running") send({ kind: "pause", trigger: "tab_hidden" });
  });
  document.addEventListener("keydown", (ev: KeyboardEvent) => {
    if (!confirmOpen || (ev.key !== "Escape" && ev.code !== "Escape")) return;
    ev.preventDefault();
    api.dismiss();
  });

  const api: MissionScreen = {
    enter(): void {
      if (introClosed) return;
      introClosed = true;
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
        confirmOpen = true;
        render();
        return;
      }
      if (mission === "ended") send({ kind: "return_to_selection" });
    },
    dismiss(): void {
      if (!confirmOpen) return;
      confirmOpen = false;
      render();
    },
    confirmAbandon(): void {
      if (!confirmOpen) return;
      confirmOpen = false;
      send({ kind: "return_to_selection" });
      render();
    },
    get currentScreen(): Screen {
      return current();
    },
    get introClosed(): UiFlag {
      return introClosed;
    },
    get selectedArea(): AreaId | null {
      return selectedArea;
    },
    get confirmOpen(): UiFlag {
      return confirmOpen;
    },
    get confirmFocus(): ConfirmFocus | null {
      return confirmOpen ? "continue" : null;
    },
    get areaChoices(): readonly AreaChoice[] {
      return areas();
    },
    get areaListMessage(): UiText | null {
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
