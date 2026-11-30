// @vitest-environment jsdom
// C-21 任務の画面（web-shell）のテスト。画面の決定表・操作と送る CMD・タブが隠れたとき・結果の表示・コアが止まったとき。
// 出典: docs/detailed-design/web-shell.md 2.2（C-21）、2.2.1 の決定表、2.2.2、2.2.3、2.2.4、2.2.6、3.2、4.1。
// 関連 AC: AC-004・AC-005・AC-009・AC-010・AC-068・AC-069・AC-082・AC-083・AC-098・AC-102〜AC-106（FR-002・FR-003・FR-028・FR-029・FR-035）。
//
// 入力は本物の C-20（web/testing/bridge.ts の makeHarness）に型どおりの通知を流して作る。タブの可視状態は document.hidden と visibilitychange、
// 確認ダイアログの Esc は document の keydown（key・code = "Escape"）で与える。
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   web/screens/missionScreen.ts:
//     decideScreen(input: { introClosed: boolean; mission: MissionMirror; selectedArea: AreaId | null; core: CoreStatus }): Screen   決定表（2.2.1）
//     createMissionScreen(deps: { client: C-20 のクライアント; root: HTMLElement（画面の入れ物）; reload(): void; shortcuts(): readonly { code: string; label: string; kind: string }[] }): MissionScreen
//     MissionScreen = {
//       // 操作（画面の押下）
//       enter(): void                   「発令所に入る」。onEnter の購読者を 1 回だけ呼ぶ
//       onEnter(l: () => void): void
//       selectArea(id: AreaId): void    一覧に無い ID は無視
//       launch(): void                  出撃（CMD-11）
//       back(): void                    SCR-005 の戻る（海域の選択を「なし」にするだけ）
//       pause(): void  resume(): void  retry(): void
//       backToSelect(): void            任務中は確認ダイアログを出す。結果画面は CMD-13 をすぐ送る。コアが止まっているときはページを読み込み直す
//       dismiss(): void                 確認の「続ける」。Esc も同じ
//       confirmAbandon(): void          確認の「放棄する」
//       // 読み取り
//       readonly currentScreen: Screen; readonly introClosed: boolean; readonly selectedArea: AreaId | null
//       readonly confirmOpen: boolean; readonly confirmFocus: "continue" | "abandon" | null
//       readonly areaChoices: readonly { id: AreaId; name: string; selectable: boolean }[]; readonly areaListMessage: string | null
//       readonly resultView: { outcome: "success" | "failure" | null }
//       readonly visibleActions: readonly string[]       core_stopped のとき ["back_to_select"]
//     }
//   web/logic/types.ts: MissionMirror = "none" | "running" | "paused" | "ended" | "unreceived"、CoreStatus = "running" | "stopped"、
//     Screen = "SCR-001" | "core_stopped" | "SCR-004" | "paused_overlay" | "none" | "SCR-002" | "SCR-005"

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import fc from "fast-check";
import { createMissionScreen, decideScreen } from "./missionScreen";
import type { CoreStatus, MissionMirror, Screen } from "../logic/types";
import { formatDuration } from "../logic/format";
import { AREA_A, AREA_B, AREA_C, area, makeHarness, must, ntfMissionResult, ntfMissionState, ntfReady, secs } from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import type { TacticTag } from "../logic/events";
import { toAreaId } from "../logic/values";
import type { AreaId } from "../logic/values";

// ---- 決定表（2.2.1）----
type Input = { introClosed: boolean; mission: MissionMirror; selectedArea: AreaId | null; core: CoreStatus };
const input = (over: Partial<Input> = {}): Input => ({ introClosed: true, mission: "none", selectedArea: null, core: "running", ...over });

describe("決定表（2.2.1）: 上から順に当てはめる", () => {
  it("行 1: 導入画面を閉じていなければ SCR-001 導入画面", () => {
    expect(decideScreen(input({ introClosed: false }))).toBe<Screen>("SCR-001");
  });

  it("行 1 が行 1a より先: 導入画面を閉じていなければ、コアが止まっていても導入画面", () => {
    expect(decideScreen(input({ introClosed: false, core: "stopped" }))).toBe<Screen>("SCR-001");
  });

  it.each(["none", "running", "paused", "ended", "unreceived"] as const)("行 1a: コアが止まったら、任務の状態 %s に関係なく続けられない表示", (mission) => {
    expect(decideScreen(input({ core: "stopped", mission }))).toBe<Screen>("core_stopped");
  });

  it("行 2: 任務が ended なら SCR-004 任務結果画面", () => {
    expect(decideScreen(input({ mission: "ended" }))).toBe<Screen>("SCR-004");
  });

  it("行 3: 任務が paused なら一時停止の表示（SCR-003 の上に重ねる）", () => {
    expect(decideScreen(input({ mission: "paused" }))).toBe<Screen>("paused_overlay");
  });

  it("行 4: 任務が running なら画面なし（HUD と水中映像）", () => {
    expect(decideScreen(input({ mission: "running" }))).toBe<Screen>("none");
  });

  it.each(["none", "unreceived"] as const)("行 5: 任務 %s かつ海域なしは SCR-002 海域選択", (mission) => {
    expect(decideScreen(input({ mission, selectedArea: null }))).toBe<Screen>("SCR-002");
  });

  it.each(["none", "unreceived"] as const)("行 6: 任務 %s かつ海域設定済みは SCR-005 任務の目的", (mission) => {
    expect(decideScreen(input({ mission, selectedArea: AREA_A }))).toBe<Screen>("SCR-005");
  });

  it("RL-05 未受信を none と同じ画面にする（表の 5・6）", () => {
    expect(decideScreen(input({ mission: "unreceived", selectedArea: AREA_A }))).toBe(decideScreen(input({ mission: "none", selectedArea: AREA_A })));
  });

  it("running・paused・ended は選択中の海域を見ない（海域の選択の有無で画面を変えない）", () => {
    for (const mission of ["running", "paused", "ended"] as const) {
      expect(decideScreen(input({ mission, selectedArea: AREA_A }))).toBe(decideScreen(input({ mission, selectedArea: null })));
    }
  });

  const inputArb = fc.record({
    introClosed: fc.boolean(),
    mission: fc.constantFrom<MissionMirror>("none", "running", "paused", "ended", "unreceived"),
    selectedArea: fc.option(fc.constantFrom(AREA_A, AREA_B, AREA_C), { nil: null }),
    core: fc.constantFrom<CoreStatus>("running", "stopped"),
  });

  // 出典: 2.2.1「上から順に当てはめる」。全入力（2×5×4×2 = 80 通り）で画面が 1 つに決まる
  it("プロパティ: 任意の入力で画面が決まり、7 種のどれかになる", () => {
    const all: readonly Screen[] = ["SCR-001", "core_stopped", "SCR-004", "paused_overlay", "none", "SCR-002", "SCR-005"];
    fc.assert(fc.property(inputArb, (i) => all.includes(decideScreen(i))));
  });

  // 出典: 2.2.1「海域が選ばれたかや所要時間が 0 かといった中身から画面を推し量らない」（GL-008）。海域の ID の値を変えても画面は変わらない
  it("プロパティ: 海域の ID の値だけを変えても画面は変わらない（中身で推し量らない）", () => {
    fc.assert(
      fc.property(inputArb, fc.constantFrom(AREA_A, AREA_B, AREA_C), (i, other) => {
        const swapped = { ...i, selectedArea: i.selectedArea === null ? null : other };
        return decideScreen(i) === decideScreen(swapped);
      }),
    );
  });
});

// ---- 画面の動き ----
interface Setup {
  readonly h: Harness;
  readonly screen: ReturnType<typeof createMissionScreen>;
  readonly root: HTMLElement;
  readonly reload: ReturnType<typeof vi.fn>;
}

function setup(opts: { areas?: ReturnType<typeof area>[] | null; attachCore?: boolean } = {}): Setup {
  document.body.innerHTML = `<div id="screens"></div>`;
  const root = document.getElementById("screens") as HTMLElement;
  const h = makeHarness({ attachCore: opts.attachCore });
  const reload = vi.fn();
  const shortcuts = () => [
    { code: "KeyA", label: "KEY-ALPHA", kind: "adjust" },
    { code: "KeyT", label: "KEY-BRAVO", kind: "fire_torpedo" },
  ];
  const screen = createMissionScreen({ client: h.client, root, reload, shortcuts } as never);
  if (opts.areas !== null) h.emit(ntfReady(opts.areas ?? [area(AREA_A), area(AREA_B), area(AREA_C)]));
  return { h, screen, root, reload };
}

function setHidden(hidden: boolean): void {
  vi.spyOn(document, "hidden", "get").mockReturnValue(hidden);
  document.dispatchEvent(new Event("visibilitychange"));
}

const mission = (h: Harness, state: "in_progress" | "paused" | "ended" | null, trigger = state === null ? "return_to_selection" : "sortie"): void =>
  h.emit(ntfMissionState(state, trigger as never, 0));

beforeEach(() => {
  document.body.innerHTML = "";
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe("導入画面（SCR-001。AC-004・AC-005）", () => {
  it("最初は導入画面（IntroClosed は偽）", () => {
    const { screen } = setup();
    expect(screen.introClosed).toBe(false);
    expect(screen.currentScreen).toBe<Screen>("SCR-001");
  });

  it("AC-005 「発令所に入る」で IntroClosed が真になり、onEnter の購読者に 1 回通知する（押された同じ呼び出しの中で）", () => {
    const { screen } = setup();
    const onEnter = vi.fn();
    screen.onEnter(onEnter);
    screen.enter();
    expect(onEnter).toHaveBeenCalledTimes(1); // enter() が戻る前（await や setTimeout をはさまない）
    expect(screen.introClosed).toBe(true);
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
  });

  it("導入画面は一度閉じたら戻らない。2 回目の enter では購読者を呼ばない", () => {
    const { screen, h } = setup();
    const onEnter = vi.fn();
    screen.onEnter(onEnter);
    screen.enter();
    screen.enter();
    mission(h, null);
    expect(onEnter).toHaveBeenCalledTimes(1);
    expect(screen.introClosed).toBe(true);
    expect(screen.currentScreen).not.toBe<Screen>("SCR-001");
  });

  it("音の開始の成否（購読者が例外を出しても）は導入画面を閉じる処理に影響しない", () => {
    const { screen } = setup();
    screen.onEnter(() => {
      throw new Error("audio");
    });
    expect(() => screen.enter()).not.toThrow();
    expect(screen.introClosed).toBe(true);
  });
});

describe("海域の選択（SCR-002。AC-009・AC-082・AC-083）", () => {
  it("AC-009 海域の選択肢は NTF-01 の一覧の順に、3 つとも最初から選べる", () => {
    const { screen } = setup();
    expect(screen.areaChoices.map((c) => c.id)).toEqual([AREA_A, AREA_B, AREA_C]);
    expect(screen.areaChoices.every((c) => c.selectable)).toBe(true);
  });

  it("選択肢の数を決め打ちしない（2 件の一覧なら 2 件、1 件なら 1 件）", () => {
    expect(setup({ areas: [area(AREA_A), area(AREA_B)] }).screen.areaChoices).toHaveLength(2);
    expect(setup({ areas: [area(AREA_C)] }).screen.areaChoices).toHaveLength(1);
  });

  it("U-WS-06 一覧が未受信（NTF-01 が来ていない）なら、選択肢を出さず、固定の文言を出す", () => {
    const { screen, root } = setup({ areas: null });
    screen.enter();
    expect(screen.areaChoices).toEqual([]);
    expect(screen.areaListMessage).toBe("海域の一覧を取得できていません");
    expect(root.textContent).toContain("海域の一覧を取得できていません");
  });

  it("一覧を受け取ったあとは、固定の文言は出さない", () => {
    const { screen } = setup();
    expect(screen.areaListMessage).toBeNull();
  });

  it("AC-082 海域を選ぶと選択中の海域を設定し、CMD は送らず、画面は SCR-005（任務の目的）になる", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_B);
    expect(screen.selectedArea).toBe(AREA_B);
    expect(screen.currentScreen).toBe<Screen>("SCR-005");
    expect(h.sent).toEqual([]);
  });

  it("一覧に無い海域の ID は選べない（選択中は「なし」のまま）", () => {
    const { screen } = setup();
    screen.enter();
    screen.selectArea(must(toAreaId("area-zzz")));
    expect(screen.selectedArea).toBeNull();
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
  });

  it("AC-083 海域の選択肢の画面に、C-22 の割り当ての一覧から作った操作の説明（キー）を出す", () => {
    const { screen, root } = setup();
    screen.enter();
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
    expect(root.textContent).toContain("KEY-ALPHA");
    expect(root.textContent).toContain("KEY-BRAVO");
  });

  it("2.2.4 海域の名称と任務の目的は、HTML として解釈させずテキストで出す（textContent）", () => {
    const evil = area(AREA_A, "<img src=x onerror=alert(1)>", "<b>目的</b>");
    const { screen, root } = setup({ areas: [evil, area(AREA_B)] });
    screen.enter();
    expect(root.querySelector("img")).toBeNull();
    expect(root.textContent).toContain("<img src=x onerror=alert(1)>");
    screen.selectArea(AREA_A);
    expect(root.querySelector("b")).toBeNull();
    expect(root.textContent).toContain("<b>目的</b>");
  });

  it("SCR-005 選んだ海域の名称と任務の目的を出す（EV-02 の表示）", () => {
    const { screen, root } = setup({ areas: [area(AREA_A, "東京湾", "相模トラフを突破する"), area(AREA_B)] });
    screen.enter();
    screen.selectArea(AREA_A);
    expect(root.textContent).toContain("東京湾");
    expect(root.textContent).toContain("相模トラフを突破する");
  });
});

describe("出撃・戻る・一時停止・再挑戦（2.2.2）", () => {
  it("AC-010 出撃で CMD-11 を海域の ID で送り、画面は NTF-07 まで変えない", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    expect(h.sent).toEqual([{ kind: "sortie", areaId: AREA_A }]);
    expect(screen.currentScreen).toBe<Screen>("SCR-005");
  });

  it("出撃の連打は止めず 2 回送る（2 回目はコアが DE-13 で拒否する。ボタンを無効化しない）", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    screen.launch();
    expect(h.sent.filter((c) => c.kind === "sortie")).toHaveLength(2);
  });

  it("SCR-005 の戻るは選択を「なし」にするだけで、コアへ送らない", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.back();
    expect(screen.selectedArea).toBeNull();
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
    expect(h.sent).toEqual([]);
  });

  it("NTF-07（進行中）を受けると画面なし（HUD）になり、選択中の海域は「なし」に戻る", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    mission(h, "in_progress");
    expect(screen.currentScreen).toBe<Screen>("none");
    expect(screen.selectedArea).toBeNull();
  });

  it.each(["ended", "paused"] as const)("任務 %s では選択中の海域を保持する", (state) => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    mission(h, state, );
    expect(screen.selectedArea).toBe(AREA_A);
  });

  it("任務なし（state が null）を受けると、選択中の海域は「なし」に戻り、海域選択に戻る", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    mission(h, null);
    expect(screen.selectedArea).toBeNull();
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
  });

  it("CMD-14 一時停止を送っても、画面は NTF-07 が来るまで変えない", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "in_progress");
    screen.pause();
    expect(h.sent).toEqual([{ kind: "pause", trigger: "requested" }]);
    expect(screen.currentScreen).toBe<Screen>("none");
    mission(h, "paused", "pause_requested");
    expect(screen.currentScreen).toBe<Screen>("paused_overlay");
  });

  it("CMD-15 再開を送り、NTF-07（進行中）で一時停止の表示が消える", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "paused", "pause_requested");
    screen.resume();
    expect(h.sent).toEqual([{ kind: "resume" }]);
    expect(screen.currentScreen).toBe<Screen>("paused_overlay");
    mission(h, "in_progress", "resume");
    expect(screen.currentScreen).toBe<Screen>("none");
  });

  it("AC-068 結果画面の再挑戦は CMD-12 を送る（海域の選択は使わない）", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "ended", "achieved");
    screen.retry();
    expect(h.sent).toEqual([{ kind: "retry" }]);
  });

  it("AC-069 結果画面の「海域の選択へ戻る」は確認なしで CMD-13 を送る（任務が終わっているため）", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "ended", "achieved");
    screen.backToSelect();
    expect(screen.confirmOpen).toBe(false);
    expect(h.sent).toEqual([{ kind: "return_to_selection" }]);
  });

  it("DE-13 コアが拒否した（NTF-07 が来ない）ときは、何も変わらず画面はそのまま残る", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    expect(h.sent).toHaveLength(1);
    expect(screen.currentScreen).toBe<Screen>("SCR-005");
    expect(screen.selectedArea).toBe(AREA_A);
  });

  it("画面の操作は、HUD の下令を無効にしない（C-21 は C-22 のキーに何もしない）", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "in_progress");
    const ev = new KeyboardEvent("keydown", { code: "KeyA", bubbles: true, cancelable: true });
    document.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(false);
  });
});

describe("任務中の「海域の選択へ戻る」の確認（UX-001。2.2.2）", () => {
  const inMission = (state: "in_progress" | "paused"): Setup => {
    const s = setup();
    s.screen.enter();
    mission(s.h, state, state === "paused" ? "pause_requested" : "sortie");
    return s;
  };

  it.each(["in_progress", "paused"] as const)("%s のとき、確認を出し、初期のフォーカスは「続ける」で、何も送らない", (state) => {
    const { screen, h } = inMission(state);
    screen.backToSelect();
    expect(screen.confirmOpen).toBe(true);
    expect(screen.confirmFocus).toBe("continue");
    expect(h.sent).toEqual([]);
  });

  it("「続ける」で閉じ、CMD-13 を送らない", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    screen.dismiss();
    expect(screen.confirmOpen).toBe(false);
    expect(h.sent).toEqual([]);
  });

  it("Esc で閉じ、CMD-13 を送らない", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
    expect(screen.confirmOpen).toBe(false);
    expect(h.sent).toEqual([]);
  });

  it("AC-105 「放棄する」を押したときだけ CMD-13 を送る（画面は NTF-07 の任務なしを待つ）", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    screen.confirmAbandon();
    expect(h.sent).toEqual([{ kind: "return_to_selection" }]);
    expect(screen.currentScreen).toBe<Screen>("none");
    mission(h, null);
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
  });

  it.each([
    ["ended", "ended"],
    ["任務なし", null],
  ] as const)("確認の表示中に NTF-07 で %s を受けたら、確認を閉じる", (_label, state) => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    mission(h, state, state === null ? "return_to_selection" : "ship_lost");
    expect(screen.confirmOpen).toBe(false);
  });

  it("U-WS-13 確認の表示中も任務は止めない（現案。CMD-14 を自動では送らない）", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    expect(h.sent.some((c) => c.kind === "pause")).toBe(false);
  });

  it("確認が開いていないとき、confirmAbandon は何も送らない", () => {
    const { screen, h } = inMission("in_progress");
    screen.confirmAbandon();
    expect(h.sent).toEqual([]);
  });
});

describe("タブが隠れたとき（2.2.3。AC-103・AC-104）", () => {
  it("AC-104 進行中にタブが隠れたら CMD-14（契機: タブが隠れた）を送る", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "in_progress");
    setHidden(true);
    expect(h.sent).toEqual([{ kind: "pause", trigger: "tab_hidden" }]);
  });

  it("AC-104 NTF-07（進行中）を受けた時点で既にタブが隠れていれば、その場で CMD-14 を送る", () => {
    const { screen, h } = setup();
    screen.enter();
    setHidden(true); // 任務の状態は未受信（進行中ではない）
    expect(h.sent).toEqual([]);
    mission(h, "in_progress");
    expect(h.sent).toEqual([{ kind: "pause", trigger: "tab_hidden" }]);
  });

  it("AC-103 タブが再び表示されても CMD を送らない（自動で再開しない）", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "in_progress");
    setHidden(true);
    h.sent.length = 0;
    mission(h, "paused", "pause_tab_hidden");
    setHidden(false);
    expect(h.sent).toEqual([]);
  });

  it.each([
    ["一時停止", "paused"],
    ["終了", "ended"],
    ["任務なし", null],
  ] as const)("進行中でない（%s）ときにタブが隠れても何もしない", (_label, state) => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, state, state === null ? "return_to_selection" : "pause_requested");
    setHidden(true);
    expect(h.sent).toEqual([]);
  });

  it("進行中でタブが表示されているとき、NTF-07（進行中）を受けても CMD-14 を送らない", () => {
    const { screen, h } = setup();
    screen.enter();
    mission(h, "in_progress");
    expect(h.sent).toEqual([]);
  });
});

describe("結果の表示（2.2.4。AC-098）", () => {
  const ended = (s: Setup, outcome: "success" | "failure", seconds: number, tactics: readonly TacticTag[] = []): void => {
    s.screen.enter();
    s.h.emit(ntfMissionResult(outcome, seconds, tactics)); // NTF-08 は同じフレームの NTF-07（ended）より先に届く
    mission(s.h, "ended", outcome === "success" ? "achieved" : "ship_lost");
  };

  it("AC-098 成否・所要時間（mm:ss）を表示する", () => {
    const s = setup();
    ended(s, "success", 93);
    expect(s.screen.currentScreen).toBe<Screen>("SCR-004");
    expect(s.screen.resultView.outcome).toBe("success");
    expect(s.root.textContent).toContain("01:33");
  });

  it("AC-098 失敗のときの成否は failure", () => {
    const s = setup();
    ended(s, "failure", 5);
    expect(s.screen.resultView.outcome).toBe("failure");
  });

  it("AC-098 使った戦術が無いときは「なし」と出す", () => {
    const s = setup();
    ended(s, "success", 10, []);
    expect(s.root.textContent).toContain("なし");
  });

  it.each<readonly [TacticTag, string]>([
    ["silent_running", "静粛航行"],
    ["thermocline", "サーモクライン"],
    ["baffle", "バッフル"],
    ["acoustic_camouflage", "音響カモフラージュ"],
    ["decoy", "デコイ"],
    ["backside_illumination", "背後からのアクティブソナー照射"],
    ["uqc_broadcast", "UQC 放送"],
  ])("AC-098 使った戦術 %s は名前「%s」で出す", (tag, name) => {
    const s = setup();
    ended(s, "success", 10, [tag]);
    expect(s.root.textContent).toContain(name);
  });

  it("使った戦術が複数のとき、すべての名前を出す", () => {
    const s = setup();
    ended(s, "success", 10, ["silent_running", "decoy", "uqc_broadcast"]);
    for (const name of ["静粛航行", "デコイ", "UQC 放送"]) expect(s.root.textContent).toContain(name);
  });

  it("2.2.4 失敗の原因（敵の魚雷・衝突）は、結果画面に出さない（AC-098 に無い）", () => {
    const s = setup();
    s.screen.enter();
    s.h.emit(ntfMissionResult("failure", 5, [], "enemy_torpedo"));
    mission(s.h, "ended", "ship_lost");
    expect(s.root.textContent).not.toMatch(/enemy_torpedo|魚雷|衝突/);
    expect(JSON.stringify(s.screen.resultView)).not.toContain("enemy_torpedo");
  });

  it("ended を先に受けた場合（順序の保険）、結果の欄は空で、後から NTF-08 が届けば入る", () => {
    const s = setup();
    s.screen.enter();
    mission(s.h, "ended", "achieved");
    expect(s.screen.currentScreen).toBe<Screen>("SCR-004");
    expect(s.screen.resultView.outcome).toBeNull();
    s.h.emit(ntfMissionResult("success", 10));
    expect(s.screen.resultView.outcome).toBe("success");
  });

  it("NTF-08 の写しは、再挑戦で進行中を受けたとき捨てる", () => {
    const s = setup();
    ended(s, "success", 10);
    mission(s.h, "in_progress", "retry");
    expect(s.screen.resultView.outcome).toBeNull();
  });

  it("NTF-08 の写しは、任務なしを受けたときも捨てる", () => {
    const s = setup();
    ended(s, "failure", 10);
    mission(s.h, null);
    expect(s.screen.resultView.outcome).toBeNull();
  });

  // 出典: 2.2.4「所要時間の表示は mm:ss（分は 2 桁以上）」。値域: 0〜100,000 秒の整数
  it("プロパティ: 任意の所要時間で、画面の文字に format.ts の mm:ss が入る", () => {
    fc.assert(
      fc.property(fc.integer({ min: 0, max: 100_000 }), (sec) => {
        const s = setup();
        ended(s, "success", sec);
        expect(s.root.textContent).toContain(formatDuration(secs(sec)));
      }),
      { numRuns: 25 },
    );
  });
});

describe("コアが止まったとき（2.2.6、U-11、AC-106）", () => {
  function stopped(): Setup {
    const s = setup({ attachCore: false });
    s.h.client.attachCore(() => {
      throw new Error("core down");
    });
    s.screen.enter();
    return s;
  }

  it("下令の送信が「受け口が失敗した」で終わると、続けられない表示と「海域の選択へ戻る」だけを出す", () => {
    const s = stopped();
    mission(s.h, "in_progress");
    s.h.client.send({ kind: "ping" });
    expect(s.screen.currentScreen).toBe<Screen>("core_stopped");
    expect(s.screen.visibleActions).toEqual(["back_to_select"]);
    expect(s.root.textContent).toContain("任務を続けられません");
  });

  it("コアが無い（attachCore の前の送信失敗）は、起動の失敗であり、続けられない表示にしない", () => {
    const s = setup({ attachCore: false });
    s.screen.enter();
    s.h.client.send({ kind: "ping" });
    expect(s.screen.currentScreen).not.toBe<Screen>("core_stopped");
  });

  it("「海域の選択へ戻る」はページを読み込み直す。CMD-13 を送らず、確認も出さない", () => {
    const s = stopped();
    s.h.client.send({ kind: "ping" });
    s.h.sent.length = 0;
    s.screen.backToSelect();
    expect(s.reload).toHaveBeenCalledTimes(1);
    expect(s.h.sent).toEqual([]);
    expect(s.screen.confirmOpen).toBe(false);
  });

  it("一度止まったら、その後の NTF-07 が来ても続けられない表示のまま（ページを開き直すまで戻さない）", () => {
    const s = stopped();
    s.h.client.send({ kind: "ping" });
    mission(s.h, "in_progress");
    expect(s.screen.currentScreen).toBe<Screen>("core_stopped");
  });

  it("コアが動いている間は、読み込み直しを呼ばない", () => {
    const s = setup();
    s.screen.enter();
    mission(s.h, "in_progress");
    expect(s.reload).not.toHaveBeenCalled();
  });
});

describe("AC-106 保存しない（3.3）", () => {
  it("導入画面から出撃・結果まで操作しても、localStorage・sessionStorage・Cookie に何も書かない", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    mission(h, "in_progress");
    h.emit(ntfMissionResult("success", 30));
    mission(h, "ended", "achieved");
    expect(window.localStorage.length).toBe(0);
    expect(window.sessionStorage.length).toBe(0);
    expect(document.cookie).toBe("");
  });

  it("新しく作ると、必ず導入画面から始まる（以前の進行を引き継がない）", () => {
    const first = setup();
    first.screen.enter();
    mission(first.h, "in_progress");
    const second = setup();
    expect(second.screen.currentScreen).toBe<Screen>("SCR-001");
  });
});
