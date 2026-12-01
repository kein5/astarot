// What a hotkey, the tray menu, the control panel and the sending pill may do to an open Talk AI
// conversation (#1501, decided on 2026-11-29 in PR #1497 ★2): end it, stop the answer, and end the
// user's turn on a server that waits for it. None starts a conversation: a start always asks for
// consent on the Talk AI page (ADR-018). The session (useTalkAiSession.ts) puts its handlers here
// when it loads; each does nothing without an open conversation it applies to.
export type TalkAiAction = (() => unknown) | null;
// A proxy session (#1565) takes "Stop the answer" as its own, and Resume while it holds back: the
// proxy's module (useTalkAiProxy.ts) puts those here, and the session's interrupt hands a proxy
// session's on to it.
export type TalkAiActions = { stop: TalkAiAction; interrupt: TalkAiAction; endTurn: TalkAiAction; stopAnswer: TalkAiAction; resume: TalkAiAction };

export const talkAiActions: TalkAiActions = { stop: null, interrupt: null, endTurn: null, stopAnswer: null, resume: null };
