// What a hotkey, the tray menu, the control panel and the sending pill may do to an open Talk AI
// conversation (#1501, decided on 2026-11-29 in PR #1497 ★2): end it, stop the answer, and end the
// user's turn on a server that waits for it. None starts a conversation: a start always asks for
// consent on the Talk AI page (ADR-018). The session (useTalkAiSession.ts) puts its handlers here
// when it loads, as the voice controls do (voiceActions.ts); each does nothing without an open
// conversation it applies to.
export type TalkAiAction = (() => unknown) | null;
export type TalkAiActions = { stop: TalkAiAction; interrupt: TalkAiAction; endTurn: TalkAiAction };

export const talkAiActions: TalkAiActions = { stop: null, interrupt: null, endTurn: null };
