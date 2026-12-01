// @vitest-environment jsdom
// C-21 任務の画面（web-shell）のテスト。画面の決定表・操作と送る CMD・タブが隠れたとき・結果の表示・コアが止まったとき。
// 出典: docs/detailed-design/web-shell.md 2.2（C-21）、2.2.1 の決定表、2.2.2、2.2.3、2.2.4、2.2.6、3.2、4.1。
// 関連 AC: AC-004・AC-005・AC-009・AC-010・AC-068・AC-069・AC-082・AC-083・AC-098・AC-102〜AC-106（FR-002・FR-003・FR-028・FR-029・FR-035）。
//
// 入力は本物の C-20（web/testing/bridge.ts の makeHarness）に型どおりの通知を流して作る。タブの可視状態は document.hidden と visibilitychange、
// 確認ダイアログの Esc は document の keydown（key・code = "Escape"）で与える。
// 実装が足す公開物（このテストが仕様。名前は設計に無く、設計の曖昧さとして返却に挙げる）:
//   web/screens/missionScreen.ts:
//     decideScreen(input: { introClosed: OpenState; mission: MissionMirror; selectedArea: AreaId | null; core: CoreStatus }): Screen   決定表（2.2.1）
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
//       readonly currentScreen: Screen; readonly introClosed: OpenState; readonly selectedArea: AreaId | null
//       readonly confirmOpen: OpenState; readonly confirmFocus: "continue" | "abandon" | null
//       readonly areaChoices: readonly { id: AreaId; name: string; selectable: Selectability }[]; readonly areaListMessage: string | null
//       readonly resultView: { outcome: "success" | "failure" | null }
//       readonly visibleActions: readonly string[]       core_stopped のとき ["back_to_select"]
//     }
//   web/logic/types.ts: MissionMirror = "none" | "running" | "paused" | "ended" | "unreceived"、CoreStatus = "running" | "stopped"、
//     Screen = "SCR-001" | "core_stopped" | "SCR-004" | "paused_overlay" | "none" | "SCR-002" | "SCR-005"

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import fc from "fast-check";
import { createMissionScreen, decideScreen } from "./missionScreen";
import { createOrderInput } from "../hud/orderInput";
import type { CoreStatus, MissionMirror, OpenState, Presence, Screen } from "../logic/types";
import { formatDuration } from "../logic/format";
import { AREA_A, AREA_B, AREA_C, area, makeHarness, must, ntfMissionResult, ntfMissionState, ntfReady, secs } from "../testing/bridge";
import type { Harness } from "../testing/bridge";
import type { TacticTag } from "../logic/events";
import { toAreaId } from "../logic/values";
import type { AreaId } from "../logic/values";

// ---- 決定表（2.2.1）----
type Input = { introClosed: OpenState; mission: MissionMirror; selectedArea: AreaId | null; core: CoreStatus };
const input = (over: Partial<Input> = {}): Input => ({ introClosed: "closed", mission: "none", selectedArea: null, core: "running", ...over });

describe("決定表（2.2.1）: 上から順に当てはめる", () => {
  it("行 1: 導入画面を閉じていなければ SCR-001 導入画面", () => {
    expect(decideScreen(input({ introClosed: "open" }))).toBe<Screen>("SCR-001");
  });

  it("行 1 が行 1a より先: 導入画面を閉じていなければ、コアが止まっていても導入画面", () => {
    expect(decideScreen(input({ introClosed: "open", core: "stopped" }))).toBe<Screen>("SCR-001");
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
    introClosed: fc.constantFrom<OpenState>("open", "closed"),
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

// C-22 の shortcutList() の行（web-hud 3.2）。操作の名前・キーの表示・ボタンの表示名（無ければ「なし」）・下令の種類を持つ。
// kind は内部の識別子で、画面に出してはならない（2.2.4）。名前・文字は、画面の文言と取り違えないよう、わざと作り物にしてある。
const SHORTCUT_LINES = [
  { code: "KeyA", name: "NAME-ALPHA", label: "KEY-ALPHA", kind: "internal_kind_adjust", buttonLabel: "なし" },
  { code: "KeyT", name: "NAME-BRAVO", label: "KEY-BRAVO", kind: "internal_kind_torpedo", buttonLabel: "BTN-BRAVO" },
] as const;

// web-shell 2.3.6: hud-root（HUD 全体の入れ物。tabindex="-1"）と画面の入れ物。2.2.7 のフォーカスの移し先
function setup(opts: { areas?: ReturnType<typeof area>[] | null; attachCore?: Presence } = {}): Setup {
  document.body.innerHTML = `<div id="hud-root" tabindex="-1"></div><div id="screens"></div>`;
  const root = document.getElementById("screens") as HTMLElement;
  const h = makeHarness({ attachCore: opts.attachCore });
  const reload = vi.fn();
  const shortcuts = () => SHORTCUT_LINES;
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
    expect(screen.introClosed).toBe("open");
    expect(screen.currentScreen).toBe<Screen>("SCR-001");
  });

  it("AC-005 「発令所に入る」で IntroClosed が真になり、onEnter の購読者に 1 回通知する（押された同じ呼び出しの中で）", () => {
    const { screen } = setup();
    const onEnter = vi.fn();
    screen.onEnter(onEnter);
    screen.enter();
    expect(onEnter).toHaveBeenCalledTimes(1); // enter() が戻る前（await や setTimeout をはさまない）
    expect(screen.introClosed).toBe("closed");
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
    expect(screen.introClosed).toBe("closed");
    expect(screen.currentScreen).not.toBe<Screen>("SCR-001");
  });

  it("音の開始の成否（購読者が例外を出しても）は導入画面を閉じる処理に影響しない", () => {
    const { screen } = setup();
    screen.onEnter(() => {
      throw new Error("audio");
    });
    expect(() => screen.enter()).not.toThrow();
    expect(screen.introClosed).toBe("closed");
  });
});

describe("海域の選択（SCR-002。AC-009・AC-082・AC-083）", () => {
  it("AC-009 海域の選択肢は NTF-01 の一覧の順に、3 つとも最初から選べる", () => {
    const { screen } = setup();
    expect(screen.areaChoices.map((c) => c.id)).toEqual([AREA_A, AREA_B, AREA_C]);
    expect(screen.areaChoices.every((c) => c.selectable === "selectable")).toBe(true);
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

  it("AC-083 海域の選択肢の画面に、C-22 の割り当ての一覧から作った操作の説明（操作・キー・ボタン）を出す", () => {
    const { screen, root } = setup();
    screen.enter();
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
    expect(root.textContent).toContain("NAME-ALPHA");
    expect(root.textContent).toContain("KEY-ALPHA");
    expect(root.textContent).toContain("KEY-BRAVO");
    expect(root.textContent).toContain("BTN-BRAVO");
  });

  it("2.2.1 SCR-002 の見出しは tabindex=-1 で、スクリプトからだけフォーカスできる（2.2.7 の移し先）", () => {
    const { screen, root } = setup();
    screen.enter();
    const heading = root.querySelector("h1[tabindex], h2[tabindex], h3[tabindex]");
    expect(heading?.getAttribute("tabindex")).toBe("-1");
    expect(heading?.textContent).toContain("海域の選択");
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
    expect(screen.confirmOpen).toBe("closed");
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
    expect(screen.confirmOpen).toBe("open");
    expect(screen.confirmFocus).toBe("continue");
    expect(h.sent).toEqual([]);
  });

  it("「続ける」で閉じ、CMD-13 を送らない", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    screen.dismiss();
    expect(screen.confirmOpen).toBe("closed");
    expect(h.sent).toEqual([]);
  });

  it("Esc で閉じ、CMD-13 を送らない", () => {
    const { screen, h } = inMission("in_progress");
    screen.backToSelect();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
    expect(screen.confirmOpen).toBe("closed");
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
    expect(screen.confirmOpen).toBe("closed");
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
    const s = setup({ attachCore: "absent" });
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
    const s = setup({ attachCore: "absent" });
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
    expect(s.screen.confirmOpen).toBe("closed");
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

// ---- 操作の説明の表（web-shell 2.2.4、web-hud 3.8.1。AC-083）----
describe("操作の説明の表（SCR-002。2.2.4、web-hud 3.8.1。AC-083）", () => {
  const cells = (root: HTMLElement): string[][] =>
    [...root.querySelectorAll("table tbody tr")].map((tr) => [...tr.children].map((c) => (c.textContent ?? "").trim()));

  function shown(): Setup {
    const s = setup();
    s.screen.enter();
    return s;
  }

  it("AC-083 列見出し付きの表（table）で、列は「操作」「キー」「ボタン」の 3 つ", () => {
    const { root } = shown();
    expect(root.querySelectorAll("table")).toHaveLength(1);
    expect([...root.querySelectorAll("table thead th")].map((th) => th.textContent?.trim())).toEqual(["操作", "キー", "ボタン"]);
  });

  it("AC-083 1 行が 1 つの操作で、行の順は shortcutList() のまま。キーとボタンが同じ行に並ぶ", () => {
    const { root } = shown();
    expect(cells(root)).toEqual([
      ["NAME-ALPHA", "KEY-ALPHA", "なし（キーのみ）"],
      ["NAME-BRAVO", "KEY-BRAVO", "BTN-BRAVO"],
    ]);
  });

  it("AC-083 ボタンが無い操作は「なし（キーのみ）」と書き、空欄にしない。どのセルも空でない", () => {
    const { root } = shown();
    for (const row of cells(root)) for (const cell of row) expect(cell).not.toBe("");
  });

  it("2.2.4 内部の識別子（kind）や「ボタンあり」のような符丁は画面に出さない", () => {
    const { root } = shown();
    expect(root.textContent).not.toContain("internal_kind");
    expect(root.textContent).not.toContain("ボタンあり");
  });

  it("2.2.4 値はすべて textContent で入れる（HTML を含む操作の名前・キーの表示も要素にしない）", () => {
    document.body.innerHTML = `<div id="hud-root" tabindex="-1"></div><div id="screens"></div>`;
    const root = document.getElementById("screens") as HTMLElement;
    const h = makeHarness();
    const shortcuts = () => [{ code: "KeyA", name: "<b>太字</b>", label: "<i>A</i>", kind: "x", buttonLabel: "<u>ボタン</u>" }];
    const screen = createMissionScreen({ client: h.client, root, reload: vi.fn(), shortcuts } as never);
    h.emit(ntfReady());
    screen.enter();
    expect(root.querySelector("table b, table i, table u")).toBeNull();
    expect(root.textContent).toContain("<b>太字</b>");
  });

  it("操作の一覧が空でも、表を出して例外を投げない（行が 0 件）", () => {
    document.body.innerHTML = `<div id="hud-root" tabindex="-1"></div><div id="screens"></div>`;
    const root = document.getElementById("screens") as HTMLElement;
    const h = makeHarness();
    const screen = createMissionScreen({ client: h.client, root, reload: vi.fn(), shortcuts: () => [] } as never);
    h.emit(ntfReady());
    expect(() => screen.enter()).not.toThrow();
    expect(cells(root)).toEqual([]);
  });

  it("AC-083 本物の C-22 の shortcutList() をそのまま渡すと、表の行は 11 操作で、行ごとに名前・キー・ボタンの表示名が並ぶ", () => {
    document.body.innerHTML = `
      <div id="hud-root" tabindex="-1">
        <form id="orders">
          <button id="btn-silent" type="button">静粛航行<span class="key-hint">C</span></button>
          <button id="btn-ping" type="button">ピン<span class="key-hint">Space</span></button>
          <button id="btn-torpedo" type="button">魚雷<span class="key-hint">T</span></button>
          <button id="btn-decoy" type="button">デコイ<span class="key-hint">V</span></button>
          <button id="btn-uqc" type="button">UQC 放送<span class="key-hint">U</span></button>
        </form>
      </div>
      <div id="screens"></div>`;
    const root = document.getElementById("screens") as HTMLElement;
    const h = makeHarness();
    const input = createOrderInput(h.client, h.client);
    const screen = createMissionScreen({ client: h.client, root, reload: vi.fn(), shortcuts: () => input.shortcutList() } as never);
    h.emit(ntfReady());
    screen.enter();

    // buttonLabel は C-22 が足す欄（型にはまだ無い）ので、unknown を経由して読む
    const list = input.shortcutList() as unknown as ReadonlyArray<{ name: string; label: string; buttonLabel: string }>;
    expect(cells(root)).toEqual(list.map((r) => [r.name, r.label, r.buttonLabel === "なし" ? "なし（キーのみ）" : r.buttonLabel]));
    expect(cells(root)).toHaveLength(11);
    expect(cells(root).find((r) => r[1] === "T")).toEqual(["魚雷の発射", "T", "魚雷"]);
    expect(cells(root).find((r) => r[1] === "A")?.[2]).toBe("なし（キーのみ）");
    expect(root.textContent).not.toMatch(/\b(adjust|fire_torpedo|deploy_decoy|start_broadcast|silent|ping)\b/);
  });
});

// ---- フォーカスの戻り先（web-shell 2.2.7。WCAG 2.4.3・2.4.11）----
// 進行中のフォーカスはボタンでも body でもなく hud-root（tabindex=-1）に置く。ボタンに置くと、下令のキー（Space など）が効かなくなるため。
describe("フォーカスの戻り先（2.2.7）", () => {
  const active = (): HTMLElement | null => document.activeElement as HTMLElement | null;
  const activeText = (): string => (active()?.textContent ?? "").trim();
  const click = (root: HTMLElement, label: string): void => {
    const button = [...root.querySelectorAll("button")].find((b) => b.textContent === label);
    if (button === undefined) throw new Error(`ボタン「${label}」が無い`);
    button.focus();
    button.click();
  };
  const running = (): Setup => {
    const s = setup();
    s.screen.enter();
    mission(s.h, "in_progress", "sortie");
    return s;
  };
  const paused = (): Setup => {
    const s = running();
    mission(s.h, "paused", "pause_requested");
    return s;
  };
  const esc = (): void => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
  };

  it.each(["pause_requested", "pause_tab_hidden"] as const)("一時停止にした（契機 %s）直後、フォーカスは一時停止中の表示の「再開」ボタンに移る", (trigger) => {
    const { h } = running();
    mission(h, "paused", trigger);
    expect(activeText()).toBe("再開");
  });

  it("一時停止にしたとき確認ダイアログが開いていれば、フォーカスは動かさない（「続ける」のまま）", () => {
    const { screen, h } = running();
    screen.backToSelect();
    mission(h, "paused", "pause_tab_hidden");
    expect(activeText()).toBe("続ける");
  });

  it("再開した（「再開」ボタンを押し、NTF-07 で進行中になった）直後、フォーカスは hud-root に移る（「一時停止」ボタンではない）", () => {
    const { root, h } = paused();
    click(root, "再開");
    expect(h.sent).toContainEqual({ kind: "resume" });
    mission(h, "in_progress", "resume");
    expect(active()?.id).toBe("hud-root");
  });

  it("再開したとき確認ダイアログが開いていれば、フォーカスは動かさない", () => {
    const { screen, h } = paused();
    screen.backToSelect();
    mission(h, "in_progress", "resume");
    expect(activeText()).toBe("続ける");
  });

  it("放棄の確認を開くと、フォーカスは「続ける」ボタン（取り消しが既定）。ダイアログは aria-modal で、背後の hud-root は操作不可（inert）", () => {
    const { screen, root } = running();
    screen.backToSelect();
    expect(activeText()).toBe("続ける");
    expect(root.querySelector("[role='alertdialog']")?.getAttribute("aria-modal")).toBe("true");
    expect(document.getElementById("hud-root")?.hasAttribute("inert")).toBe(true);
  });

  // UX-V13・UX-V15: ダイアログの外へ Tab で出さない（WCAG 2.1.2・2.4.3）
  const tab = (shift = false): KeyboardEvent => {
    const ev = new KeyboardEvent("keydown", { key: "Tab", code: "Tab", shiftKey: shift, bubbles: true, cancelable: true });
    (document.activeElement ?? document.body).dispatchEvent(ev);
    return ev;
  };
  const dialogButtons = (root: HTMLElement): HTMLElement[] => [...root.querySelectorAll<HTMLElement>("[role='alertdialog'] button")];

  it("UX-V13 放棄の確認の間、Tab はダイアログの中のボタンだけを循環し、外へ出ない", () => {
    const { screen, root } = running();
    screen.backToSelect();
    const inside = dialogButtons(root);
    expect(inside.length).toBeGreaterThanOrEqual(2);
    for (let i = 0; i < inside.length * 3 + 1; i++) {
      const ev = tab();
      expect(ev.defaultPrevented).toBe(true);
      expect(inside, `Tab ${i + 1} 回目`).toContain(active());
      expect(document.activeElement).not.toBe(document.body);
    }
  });

  it("UX-V13 放棄の確認の間、Shift+Tab もダイアログの中のボタンだけを循環し、外へ出ない", () => {
    const { screen, root } = running();
    screen.backToSelect();
    const inside = dialogButtons(root);
    for (let i = 0; i < inside.length * 3 + 1; i++) {
      tab(true);
      expect(inside, `Shift+Tab ${i + 1} 回目`).toContain(active());
    }
  });

  it("UX-V13 最後のボタンから Tab で最初へ、最初のボタンから Shift+Tab で最後へ戻る", () => {
    const { screen, root } = running();
    screen.backToSelect();
    const inside = dialogButtons(root);
    inside[inside.length - 1]?.focus();
    tab();
    expect(active()).toBe(inside[0]);
    tab(true);
    expect(active()).toBe(inside[inside.length - 1]);
  });

  it("UX-V13 放棄の確認の間、背後の hud-root と帯（一時停止中の表示）は inert", () => {
    const { screen, root } = paused();
    screen.backToSelect();
    expect(document.getElementById("hud-root")?.hasAttribute("inert")).toBe(true);
    const band = root.firstElementChild;
    expect(band?.getAttribute("role")).not.toBe("alertdialog");
    expect(band?.hasAttribute("inert")).toBe(true);
    for (let i = 0; i < 6; i++) {
      tab();
      expect(root.querySelector("[role='alertdialog']")?.contains(active())).toBe(true);
    }
  });

  it("UX-V13 確認を閉じると、hud-root・帯の inert が外れる", () => {
    const { screen, root } = paused();
    screen.backToSelect();
    screen.dismiss();
    expect(document.getElementById("hud-root")?.hasAttribute("inert")).toBe(false);
    expect(root.firstElementChild?.hasAttribute("inert")).toBe(false);
  });

  it("UX-V15 入場のダイアログ（導入画面）の間も、Tab は中のボタンだけを循環し、背後の hud-root は inert", () => {
    const { root } = setup();
    expect(document.getElementById("hud-root")?.hasAttribute("inert")).toBe(true);
    const inside = [...root.querySelectorAll<HTMLElement>("button")];
    expect(inside.length).toBeGreaterThanOrEqual(1);
    for (let i = 0; i < inside.length * 3 + 1; i++) {
      tab();
      expect(inside).toContain(active());
    }
    tab(true);
    expect(inside).toContain(active());
  });

  it("進行中の hud-root は inert にしない（フォーカスを受け、下令のキーを受けるため）", () => {
    running();
    expect(document.getElementById("hud-root")?.hasAttribute("inert")).toBe(false);
  });

  it.each<readonly [string, (s: Setup) => void]>([
    ["「続ける」", (s) => s.screen.dismiss()],
    ["Esc", () => esc()],
  ])("進行中に放棄の確認を取り消す（%s）と、フォーカスは hud-root に戻る（Space が効く場所）", (_label, cancel) => {
    const s = running();
    click(s.root, "海域の選択へ戻る");
    expect(s.screen.confirmOpen).toBe("open");
    cancel(s);
    expect(s.screen.confirmOpen).toBe("closed");
    expect(active()?.id).toBe("hud-root");
  });

  it.each<readonly [string, (s: Setup) => void]>([
    ["「続ける」", (s) => s.screen.dismiss()],
    ["Esc", () => esc()],
  ])("一時停止中に放棄の確認を取り消す（%s）と、フォーカスは押した元の「海域の選択へ戻る」ボタンに戻る", (_label, cancel) => {
    const s = paused();
    click(s.root, "海域の選択へ戻る");
    cancel(s);
    expect(s.screen.confirmOpen).toBe("closed");
    expect(activeText()).toBe("海域の選択へ戻る");
    expect(s.root.contains(active())).toBe(true);
    expect(s.root.textContent).toContain("一時停止中");
  });

  it("放棄を確定し、NTF-07（任務なし）で海域の選択に戻ると、フォーカスは SCR-002 の見出し（tabindex=-1）に移る", () => {
    const { screen, h } = running();
    screen.backToSelect();
    screen.confirmAbandon();
    mission(h, null);
    expect(active()?.getAttribute("tabindex")).toBe("-1");
    expect(activeText()).toContain("海域の選択");
    expect(screen.currentScreen).toBe<Screen>("SCR-002");
  });

  it("出撃し、NTF-07 で進行中になると、フォーカスは hud-root に移る（出撃ボタンが消える）", () => {
    const { screen, h } = setup();
    screen.enter();
    screen.selectArea(AREA_A);
    screen.launch();
    mission(h, "in_progress", "sortie");
    expect(active()?.id).toBe("hud-root");
  });

  it("再挑戦で進行中になると、フォーカスは hud-root に移る（再挑戦ボタンが消える）", () => {
    const { screen, root, h } = setup();
    screen.enter();
    h.emit(ntfMissionResult("failure", 30));
    mission(h, "ended", "ship_lost");
    click(root, "再挑戦");
    expect(h.sent).toContainEqual({ kind: "retry" });
    mission(h, "in_progress", "retry");
    expect(active()?.id).toBe("hud-root");
  });

  it("結果画面（SCR-004）から海域の選択へ戻ると、フォーカスは SCR-002 の見出しに移る", () => {
    const { screen, root, h } = setup();
    screen.enter();
    h.emit(ntfMissionResult("success", 30));
    mission(h, "ended", "achieved");
    click(root, "海域の選択へ戻る");
    expect(h.sent).toContainEqual({ kind: "return_to_selection" });
    mission(h, null);
    expect(active()?.getAttribute("tabindex")).toBe("-1");
    expect(activeText()).toContain("海域の選択");
  });

  it("コアが止まった（決定表 1a）直後、フォーカスは 1a の「海域の選択へ戻る」ボタンに移る", () => {
    const s = setup({ attachCore: "absent" });
    s.h.client.attachCore(() => {
      throw new Error("core down");
    });
    s.screen.enter();
    mission(s.h, "in_progress", "sortie");
    s.h.client.send({ kind: "ping" });
    expect(s.screen.currentScreen).toBe<Screen>("core_stopped");
    expect(activeText()).toBe("海域の選択へ戻る");
    expect(s.root.textContent).toContain("任務を続けられません");
  });

  it("移し先の要素（hud-root）が無いときは、何もせず、例外も開発者向けの記録（コンソール）への出力も無い", () => {
    const spies = (["log", "info", "warn", "error", "debug"] as const).map((m) => vi.spyOn(console, m).mockImplementation(() => {}));
    const { screen, h } = setup();
    document.getElementById("hud-root")?.remove();
    screen.enter();
    screen.selectArea(AREA_A);
    expect(() => mission(h, "in_progress", "sortie")).not.toThrow();
    expect(() => mission(h, "paused", "pause_requested")).not.toThrow();
    expect(() => mission(h, "in_progress", "resume")).not.toThrow();
    for (const spy of spies) expect(spy).not.toHaveBeenCalled();
  });

  it("移し先が隠れている（hidden）ときも、何もせず、コンソールにも出さない", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const { screen, h } = setup();
    document.getElementById("hud-root")?.setAttribute("hidden", "");
    screen.enter();
    expect(() => mission(h, "in_progress", "sortie")).not.toThrow();
    expect(active()?.id).not.toBe("hud-root");
    expect(warn).not.toHaveBeenCalled();
  });

  it("移動は、表示が変わった直後の 1 回だけ: 進行中のあと利用者が動かしたフォーカスを、同じ画面の再描画（NTF-01・同じ状態の NTF-07）で奪わない", () => {
    const { h } = running();
    expect(active()?.id).toBe("hud-root");
    const probe = document.createElement("input");
    probe.id = "probe";
    document.getElementById("hud-root")?.append(probe);
    probe.focus();
    h.emit(ntfReady());
    mission(h, "in_progress", "resume");
    expect(active()?.id).toBe("probe");
  });

  it("2.2.7 hud-root は tabindex=-1（Tab の順に入らず、スクリプトからだけフォーカスできる）", () => {
    running();
    expect(document.getElementById("hud-root")?.getAttribute("tabindex")).toBe("-1");
  });
});

// ---- 再開・出撃のあと、キーの下令が効く（C-21 のフォーカスの移動 + C-22 のキー）----
describe("フォーカスの移動のあと、下令のキーが効く（2.2.7 の前提。web-hud 2.1.2）", () => {
  const FORM = `
    <form id="orders">
      <input id="in-heading" type="text" /><input id="in-depth" type="text" /><input id="in-speed" type="text" />
      <button id="btn-silent" type="button">静粛航行<span class="key-hint">C</span></button>
      <button id="btn-ping" type="button">ピン<span class="key-hint">Space</span></button>
      <button id="btn-torpedo" type="button">魚雷<span class="key-hint">T</span></button>
      <button id="btn-decoy" type="button">デコイ<span class="key-hint">V</span></button>
      <button id="btn-uqc" type="button">UQC 放送<span class="key-hint">U</span></button>
    </form>`;

  function full(): Setup {
    document.body.innerHTML = `<div id="hud-root" tabindex="-1">${FORM}</div><div id="screens"></div>`;
    const root = document.getElementById("screens") as HTMLElement;
    const h = makeHarness();
    const input = createOrderInput(h.client, h.client);
    const reload = vi.fn();
    const screen = createMissionScreen({ client: h.client, root, reload, shortcuts: () => input.shortcutList() } as never);
    h.emit(ntfReady());
    screen.enter();
    return { h, screen, root, reload };
  }

  const press = (code: string): KeyboardEvent => {
    const target = (document.activeElement ?? document.body) as HTMLElement;
    const ev = new KeyboardEvent("keydown", { code, bubbles: true, cancelable: true });
    target.dispatchEvent(ev);
    return ev;
  };

  it("再開した直後に Space を押すと、CMD-06（アクティブソナーの発信）が送られる", () => {
    const { h, screen } = full();
    mission(h, "in_progress", "sortie");
    mission(h, "paused", "pause_requested");
    screen.resume();
    mission(h, "in_progress", "resume");
    expect(document.activeElement?.id).toBe("hud-root");
    h.sent.length = 0;
    const ev = press("Space");
    expect(h.sent).toEqual([{ kind: "ping" }]);
    expect(ev.defaultPrevented).toBe(true);
  });

  it("再開した直後に T・V・U・C のキーも効く（hud-root は入力欄でもボタンでもない）", () => {
    const { h } = full();
    mission(h, "in_progress", "sortie");
    mission(h, "paused", "pause_requested");
    mission(h, "in_progress", "resume");
    expect(document.activeElement?.id).toBe("hud-root");
    h.sent.length = 0;
    for (const code of ["KeyT", "KeyV", "KeyU", "KeyC"]) press(code);
    expect(h.sent.map((c) => c.kind)).toEqual(["fire_torpedo", "deploy_decoy", "start_broadcast", "silent"]);
  });

  it("出撃した直後（NTF-07 で進行中）に Space が効く", () => {
    const { h, screen } = full();
    screen.selectArea(AREA_A);
    screen.launch();
    mission(h, "in_progress", "sortie");
    expect(document.activeElement?.id).toBe("hud-root");
    h.sent.length = 0;
    press("Space");
    expect(h.sent).toEqual([{ kind: "ping" }]);
  });

  it("放棄の確認を取り消した直後（進行中）に Space が効く", () => {
    const { h, screen } = full();
    mission(h, "in_progress", "sortie");
    screen.backToSelect();
    screen.dismiss();
    h.sent.length = 0;
    press("Space");
    expect(h.sent).toEqual([{ kind: "ping" }]);
  });

  it("対照: 一時停止の表示にフォーカスがある間（再開ボタン上）の Space は下令にならない（ボタン本来の動作に任せる）", () => {
    const { h } = full();
    mission(h, "in_progress", "sortie");
    mission(h, "paused", "pause_requested");
    expect(document.activeElement?.textContent).toBe("再開");
    h.sent.length = 0;
    press("Space");
    expect(h.sent).toEqual([]);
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
