import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test, vi } from 'vitest';
import type { TestContext } from 'vitest';
import { hooks, loadModule, eventTarget, stubGlobals, unchecked, find, findIn, setRef, kitStandIns } from '../../logics/test/hookHarness.ts';
import { deferred, flush } from '../../logics/test/bridgeHarness.ts';
import * as chatboxLength from '../../logics/common/chatboxLength.ts';
import * as themes from '../../logics/theme/themes.ts';
import type { ThemeSetting } from '../../logics/theme/themes.ts';
import type { QuickChatBridge } from './QuickChat.tsx';

// A callback the window registers; calling it before that stops with a TypeError.
const notYet = async (_event?: unknown): Promise<void> => { throw new TypeError('the window has not registered this callback'); };

// refuseListeners: the shell does not let the window listen to its events.
async function setup(testContext: TestContext, startup?: ThemeSetting | null, { refuseListeners = false } = {}) {
    const runtime = hooks(), properties = new Map<string, string>(), removals: string[] = [], submissions: unknown[] = [];
    const callbacks: { open: (event?: unknown) => unknown; context: (event?: unknown) => unknown } = { open: notYet, context: notYet };
    let context: { language: string; enter_to_send: boolean; clear_on_send: boolean; ui_scaling: number; font_family: string; theme?: ThemeSetting | null } = {
        language: 'ja', enter_to_send: true, clear_on_send: true, ui_scaling: 150, font_family: 'Noto Sans JP', theme: null,
    };
    let focusCount = 0, hideCount = 0, contextRead: () => Promise<unknown> = () => Promise.resolve(context), hideFails = false;
    const field = { focus: () => focusCount++ };
    // The window's box, with the gap between its rows, and the length warning's height. The window
    // can be resized once the test gives growBy; a browser has none.
    const main = {}, warningBox = { offsetHeight: 0 };
    let growBy: ((delta: number) => Promise<void>) | undefined;
    const i18n = { changeLanguage: async () => {} };
    const window = eventTarget();
    stubGlobals(testContext, { window, document: { documentElement: { style: {
        setProperty: (key: string, value: string) => properties.set(key, value),
        removeProperty: (key: string) => properties.delete(key),
    } } }, getComputedStyle: (element: unknown) => ({ rowGap: element === main ? '12px' : '' }) });
    const fake = {
        context: () => contextRead(),
        onOpen: async (callback: (event?: unknown) => unknown) => {
            if (refuseListeners) throw new Error('the shell refused the listener');
            callbacks.open = callback;
            return () => removals.push('open');
        },
        onContextChanged: async (callback: (event?: unknown) => unknown) => { callbacks.context = callback; return () => removals.push('context'); },
        hide: async () => { hideCount++; if (hideFails) throw new Error('the window could not be hidden'); },
        get growBy() { return growBy; },
        submit: (request: unknown): Promise<boolean> => { submissions.push(request); return fake.handoff.promise; },
        handoff: deferred<boolean>(),
    };
    // On purpose: the test calls the window's open and context callbacks with or without an event;
    // the bridge's declared callbacks always take one. The contexts carry only the settings the
    // window applies.
    const bridge = unchecked<QuickChatBridge>(fake);
    const { QuickChat } = await loadModule<typeof import('./QuickChat.tsx')>(new URL('./QuickChat.tsx', import.meta.url), runtime, {
        '@useI18n': { useI18n: () => ({ t: (key: string) => key, i18n }) },
        '../../logics/quickChat/bridge': { quickChatBridge: bridge },
        '../../logics/common/chatboxLength': chatboxLength,
        '../../logics/theme/themes.ts': themes,
        // The theme the shell gave the page (#1259); none in a browser.
        '../../logics/theme/startupTheme.ts': { startupTheme: () => startup },
    });
    const render = () => runtime.render(QuickChat, { bridge }, tree => {
        setRef(tree, main);
        setRef(findIn(tree, node => node.type === kitStandIns.Textarea), field);
        const warning = find(tree, node => node.type === 'p' && node.props.id !== undefined);
        if (warning) setRef(warning, warningBox);
    });
    render(); await flush(); render();
    return { runtime, render, properties, callbacks, removals, bridge: fake, submissions, window,
        setContext: (next: Partial<typeof context>) => { context = { ...context, ...next }; },
        setRead: (read: () => Promise<unknown>) => { contextRead = read; },
        setHideFails: (value: boolean) => { hideFails = value; },
        setGrowBy: (value: (delta: number) => Promise<void>) => { growBy = value; }, warningBox,
        get focusCount() { return focusCount; }, get hideCount() { return hideCount; },
        field: () => findIn(render(), node => node.type === kitStandIns.Textarea).props,
    };
}

test('Quick Chat applies saved scale and a literal local font, then updates without stealing focus or changing the draft', async t => {
    const subject = await setup(t);
    assert.equal(subject.properties.get('font-size'), '93.75%');
    assert.equal(subject.properties.get('--font_family'), '"Noto Sans JP"');
    subject.field().onChange({ target: { value: '書きかけの日本語' } });
    const before = subject.focusCount;
    const font = 'Local "Quoted" \\ Font';
    subject.setContext({ ui_scaling: 200, font_family: font });
    await subject.callbacks.context({ payload: { ui_scaling: 40, font_family: 'ignored' } });
    subject.render();
    assert.equal(subject.properties.get('font-size'), '125%');
    assert.equal(subject.properties.get('--font_family'), JSON.stringify(font));
    assert.equal(subject.field().value, '書きかけの日本語');
    assert.equal(subject.focusCount, before);
    await subject.callbacks.open();
    assert.equal(subject.focusCount, before + 1);
    subject.runtime.unmount(); await flush();
    assert.deepEqual(subject.removals.sort(), ['context', 'open']);
});

test('an older context read cannot overwrite a later settings update', async t => {
    const subject = await setup(t), older = deferred();
    const before = subject.focusCount;
    subject.setRead(() => older.promise);
    const opening = subject.callbacks.open();
    subject.setRead(async () => ({ language: 'ja', ui_scaling: 180, font_family: 'New font' }));
    await subject.callbacks.context();
    older.resolve({ language: 'en', ui_scaling: 100, font_family: 'Old font' });
    await opening;
    subject.render();
    assert.equal(subject.properties.get('font-size'), '112.5%');
    assert.equal(subject.properties.get('--font_family'), '"New font"');
    assert.equal(subject.focusCount, before + 1); // The outstanding open still focuses once.
    subject.runtime.unmount();
});

// The window taking the focus (shown again from the tray or by its hotkey) reads the context again
// and puts the caret in the field. The page's listener goes with the page.
test('Quick Chat reads its context again and focuses the field when its window takes the focus', async t => {
    const subject = await setup(t);
    const before = subject.focusCount;
    subject.setContext({ ui_scaling: 200 });
    subject.window.dispatch('focus');
    await flush();
    subject.render();
    assert.equal(subject.properties.get('font-size'), '125%');
    assert.equal(subject.focusCount, before + 1);
    subject.runtime.unmount();
    assert.deepEqual(subject.window.removed.map(([type]) => type), ['focus']);
});

// A context the main window cannot answer, or listeners that cannot be set up, say that Quick Chat is not ready.
test('Quick Chat says it is not ready when its context cannot be read', async t => {
    const subject = await setup(t);
    subject.setRead(async () => { throw new Error('the main window is gone'); });
    await subject.callbacks.context();
    const status = findIn(subject.render(), node => node.props?.role === 'alert');
    assert.equal(status.props.children, 'quick_chat.quick_chat_not_ready');
    subject.runtime.unmount();
});

test('appearance updates preserve Quick Chat IME, repeat, pending and failed-handoff draft guards', async t => {
    const subject = await setup(t);
    subject.field().onChange({ target: { value: 'こんにちは' } });
    const enter = (extra?: object) => subject.field().onKeyDown({ key: 'Enter', nativeEvent: {}, preventDefault() {}, ...extra });
    subject.field().onCompositionStart(); enter(); subject.field().onCompositionEnd();
    enter({ nativeEvent: { isComposing: true } }); enter({ keyCode: 229 }); enter({ repeat: true }); enter({ shiftKey: true });
    assert.equal(subject.submissions.length, 0);
    enter(); enter();
    assert.equal(subject.submissions.length, 1);
    assert.equal(subject.field().readOnly, true, 'the draft cannot change while it is handed off');
    subject.setContext({ ui_scaling: 160 }); await subject.callbacks.context();
    subject.render().props.onKeyDown({ key: 'Escape', nativeEvent: {}, preventDefault() {} });
    assert.equal(subject.hideCount, 1);
    assert.equal(subject.field().value, 'こんにちは');
    subject.bridge.handoff.resolve(false); await flush();
    assert.equal(subject.field().value, 'こんにちは');
    assert.equal(subject.submissions.length, 1);
    assert.equal(subject.field().readOnly, false);
    subject.runtime.unmount();
});

test('minimum-size layout keeps scrollable overflow, wrapping actions and nonshrinking status text', async () => {
    const css = await readFile(new URL('./QuickChat.css.ts', import.meta.url), 'utf8');
    assert.match(css, /height: "100%",[^\n]*overflow: "auto"/);
    // The field fills the window above the actions; the kit's Textarea draws it and its focus ring.
    assert.match(css, /export const field = style\(\{ flex: 1 \}\);/);
    assert.match(css, /:focus-visible:not\(\[data-slot\]\)`, \{ outline/);
    assert.doesNotMatch(css, /textarea/);
    // Send is the kit's Button; the window keeps only its place in the row.
    assert.match(css, /export const send = style\(\{ flexShrink: 0 \}\);/);
    assert.doesNotMatch(css, /\$\{container\} button/);
    assert.match(css, /export const actions = style\(\{\s*display: "flex", flexWrap: "wrap", flexShrink: 0/);
    assert.match(css, /export const length_warning = style\(\{\s*display: "flex", flexWrap: "wrap", flexShrink: 0/);
    assert.doesNotMatch(css, /https?:|fontFace/);
});

test('Quick Chat follows the selected preset and custom theme, and resets to the default theme without stealing focus', async t => {
    const subject = await setup(t);
    assert.equal(subject.properties.has('--vox_canvas'), false);
    const before = subject.focusCount;
    subject.field().onChange({ target: { value: '下書き' } });
    subject.setContext({ theme: { preset: 'forest', custom: { base: '#261633', accent: '#a47af5' } } });
    await subject.callbacks.context();
    subject.render();
    const forest = themes.deriveTokens(themes.PRESETS.find(preset => preset.id === 'forest')?.colors ?? themes.PRESETS[0].colors);
    assert.equal(subject.properties.get('--vox_canvas'), forest['--vox_canvas']);
    assert.equal(subject.properties.get('--primary_600_color'), forest['--primary_600_color']);
    assert.equal(subject.field().value, '下書き');
    assert.equal(subject.focusCount, before);
    // Custom colours while the window stays open.
    subject.setContext({ theme: { preset: 'custom', custom: { base: '#10272b', accent: '#3fc8c2' } } });
    await subject.callbacks.context();
    subject.render();
    const custom = themes.deriveTokens({ base: '#10272b', accent: '#3fc8c2' });
    assert.equal(subject.properties.get('--vox_canvas'), custom['--vox_canvas']);
    // Back to Dark Plum: theme overrides are cleared while scale and font remain.
    subject.setContext({ theme: { preset: 'dark_plum', custom: { base: '#10272b', accent: '#3fc8c2' } } });
    await subject.callbacks.context();
    subject.render();
    assert.equal(subject.properties.has('--vox_canvas'), false);
    assert.equal(subject.properties.get('font-size'), '93.75%');
    assert.equal(subject.properties.get('--font_family'), '"Noto Sans JP"');
    subject.runtime.unmount(); await flush();
});

// #1259: the window starts in the theme the shell gave it, and keeps it until the main window's
// answer carries the theme, which it then follows.
test('Quick Chat keeps the theme it started with until its context names one', async t => {
    const midnight = { preset: 'midnight', custom: { base: '#14203a', accent: '#6ea8fe' } };
    const subject = await setup(t, midnight);
    assert.equal(subject.properties.get('--vox_canvas'), themes.deriveTokens(midnight.custom)['--vox_canvas']);
    subject.setContext({ theme: { preset: 'forest', custom: midnight.custom } });
    await subject.callbacks.context();
    subject.render();
    const forest = themes.deriveTokens(themes.PRESETS.find(preset => preset.id === 'forest')?.colors ?? themes.PRESETS[0].colors);
    assert.equal(subject.properties.get('--vox_canvas'), forest['--vox_canvas']);
});

test("send is the kit's primary Button, which waits while the field is empty or a message is handed off", async t => {
    const subject = await setup(t);
    const send = () => findIn(subject.render(), node => node.type === kitStandIns.Button).props;
    assert.deepEqual([send().tone, send().className, send().children, send().disabled], ['primary', 'send', 'quick_chat.send', true]);
    subject.field().onChange({ target: { value: '   ' } });
    assert.equal(send().disabled, true, 'only spaces');
    subject.field().onChange({ target: { value: 'こんにちは' } });
    assert.equal(send().disabled, false);
    const before = subject.focusCount;
    send().onClick();
    assert.equal(subject.submissions.length, 1);
    assert.equal(send().disabled, true, 'while the message is handed off');
    subject.bridge.handoff.resolve(true); await flush();
    // Sent and cleared: the field takes the focus back, and send waits for new words.
    assert.equal(subject.field().value, '');
    assert.equal(subject.focusCount, before + 1);
    assert.equal(send().disabled, true);
    subject.runtime.unmount(); await flush();
});

test('the line beside send says how Enter works, that a message is on its way, or why it was not sent', async t => {
    const subject = await setup(t);
    const line = () => {
        const actions = findIn(subject.render(), node => node.props?.className === 'actions');
        return findIn(actions, node => node.type === 'span').props;
    };
    assert.deepEqual([line().role, line().children], ['status', 'quick_chat.hint']);
    subject.setContext({ enter_to_send: false }); await subject.callbacks.context();
    assert.deepEqual([line().role, line().children], ['status', 'quick_chat.hint_enter_newline']);
    subject.field().onChange({ target: { value: 'こんにちは' } });
    findIn(subject.render(), node => node.type === kitStandIns.Button).props.onClick();
    assert.deepEqual([line().role, line().children], ['status', 'quick_chat.sending']);
    // Not taken by the main window: the words stay, and the line says why, as an alert.
    subject.bridge.handoff.resolve(false); await flush();
    assert.deepEqual([line().role, line().children], ['alert', 'quick_chat.quick_chat_not_ready']);
    subject.runtime.unmount(); await flush();
});

test('a message longer than the chatbox shows is described by the warning under the field', async t => {
    const subject = await setup(t);
    assert.equal(subject.field()['aria-describedby'], undefined);
    subject.field().onChange({ target: { value: 'あ'.repeat(chatboxLength.CHATBOX_MAX_LENGTH + 1) } });
    const warning = findIn(subject.render(), node => node.type === 'p' && node.props.id !== undefined);
    assert.equal(subject.field()['aria-describedby'], warning.props.id);
    subject.runtime.unmount(); await flush();
});

test('the Quick Chat box shows the same hint as the main window composer while it is empty', async t => {
    const subject = await setup(t);
    assert.equal(subject.field().placeholder, 'studio.message_placeholder');
    assert.equal(subject.field()['aria-label'], 'quick_chat.message');
    // The kit's Textarea, filling the window: no edge to drag, the window's height is the field's.
    assert.deepEqual([subject.field().fill, subject.field().className], [true, 'field']);
    subject.runtime.unmount(); await flush();
});

// The line beside send, and whether it is an alert.
const lineOf = (subject: Awaited<ReturnType<typeof setup>>) => {
    const actions = findIn(subject.render(), node => node.props?.className === 'actions');
    const line = findIn(actions, node => node.type === 'span').props;
    return [line.role, line.children];
};
const send = (subject: Awaited<ReturnType<typeof setup>>) => findIn(subject.render(), node => node.type === kitStandIns.Button).props.onClick();

test('a handoff the main window refuses says why: busy as it says, anything else as not ready; the words stay', async t => {
    for (const [reason, said] of [['quick_chat_busy', 'quick_chat_busy'], ['quick_chat_not_ready', 'quick_chat_not_ready'],
        [new Error('the channel is gone'), 'quick_chat_not_ready']] as const) {
        const subject = await setup(t);
        subject.field().onChange({ target: { value: 'こんにちは' } });
        send(subject);
        subject.bridge.handoff.reject(reason); await flush();
        assert.deepEqual(lineOf(subject), ['alert', `quick_chat.${said}`], String(reason));
        assert.equal(subject.field().value, 'こんにちは');
        assert.equal(subject.field().readOnly, false, 'it can be sent again');
        subject.runtime.unmount(); await flush();
    }
});

test('with clearing after a send turned off, the words stay in the box once they are sent', async t => {
    const subject = await setup(t);
    subject.setContext({ clear_on_send: false }); await subject.callbacks.context();
    subject.field().onChange({ target: { value: 'もう一度' } });
    send(subject);
    subject.bridge.handoff.resolve(true); await flush();
    assert.equal(subject.field().value, 'もう一度');
    assert.deepEqual(lineOf(subject), ['status', 'quick_chat.hint']);
    subject.runtime.unmount(); await flush();
});

test('a handoff not answered within five seconds says it is unconfirmed, and still waits', async t => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const subject = await setup(t);
    subject.field().onChange({ target: { value: 'こんにちは' } });
    send(subject);
    vi.advanceTimersByTime(4999);
    assert.deepEqual(lineOf(subject), ['status', 'quick_chat.sending']);
    vi.advanceTimersByTime(1);
    assert.deepEqual(lineOf(subject), ['alert', 'quick_chat.quick_chat_unconfirmed']);
    assert.equal(subject.field().readOnly, true, 'never sent twice: the words wait with it');
    subject.bridge.handoff.resolve(true); await flush();
    assert.deepEqual([lineOf(subject), subject.field().value], [['status', 'quick_chat.hint'], '']);
    subject.runtime.unmount(); await flush();
});

test('only Escape hides the window, and not while text is being composed; a hide that fails says so', async t => {
    const subject = await setup(t);
    const key = (extra: object) => subject.render().props.onKeyDown({ nativeEvent: {}, preventDefault() {}, ...extra });
    key({ key: 'Enter' }); key({ key: 'a' });
    key({ key: 'Escape', nativeEvent: { isComposing: true } }); key({ key: 'Escape', keyCode: 229 });
    subject.field().onCompositionStart(); key({ key: 'Escape' }); subject.field().onCompositionEnd();
    await flush();
    assert.equal(subject.hideCount, 0, 'Escape ends the composition first');
    subject.setHideFails(true);
    key({ key: 'Escape' });
    await flush();
    assert.equal(subject.hideCount, 1);
    assert.deepEqual(lineOf(subject), ['alert', 'quick_chat.quick_chat_not_ready']);
    subject.runtime.unmount(); await flush();
});

test('a window the shell does not let listen says it is not ready', async t => {
    const subject = await setup(t, undefined, { refuseListeners: true });
    assert.deepEqual(lineOf(subject), ['alert', 'quick_chat.quick_chat_not_ready']);
    subject.runtime.unmount(); await flush();
});

const tooLong = { target: { value: 'あ'.repeat(chatboxLength.CHATBOX_MAX_LENGTH + 1) } };

test('the window grows by the length warning and the gap above it, and shrinks back by as much when the warning goes', async t => {
    const subject = await setup(t), resized: number[] = [];
    subject.setGrowBy(async delta => { resized.push(delta); });
    subject.warningBox.offsetHeight = 30;
    subject.field().onChange(tooLong);
    subject.render();
    assert.deepEqual(resized, [42]);
    subject.render();
    assert.deepEqual(resized, [42], 'drawn again, it grows no more');
    // A larger text makes the warning taller: the window grows by the difference only.
    subject.warningBox.offsetHeight = 40;
    subject.setContext({ ui_scaling: 200 });
    await subject.callbacks.context();
    subject.render();
    assert.deepEqual(resized, [42, 10]);
    subject.field().onChange({ target: { value: 'short' } });
    subject.render();
    // The growth by 10 is still under way: the shrink waits for it, then takes back both (#1648).
    assert.deepEqual(resized, [42, 10]);
    await flush();
    assert.deepEqual(resized, [42, 10, -52]);
    subject.runtime.unmount(); await flush();
});

// #1648: what the window has grown by counts a resize only once it succeeds, and the resizes go
// one at a time, so the window ends at the height it started from.
test('after a failed growth, the warning going away does not shrink the window below where it started', async t => {
    const subject = await setup(t), resized: number[] = [];
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    subject.setGrowBy(delta => { resized.push(delta); return resized.length === 1 ? Promise.reject(new Error('not resized')) : Promise.resolve(); });
    subject.warningBox.offsetHeight = 30;
    subject.field().onChange(tooLong);
    subject.render();
    await flush();
    subject.field().onChange({ target: { value: 'short' } });
    subject.render();
    await flush();
    assert.deepEqual(resized, [42], 'nothing to take back');
    // The next warning asks again for all of its room.
    subject.field().onChange(tooLong);
    subject.render();
    await flush();
    assert.deepEqual(resized, [42, 42]);
    subject.runtime.unmount(); await flush();
});

test('a resize waits for the one under way, and asks only for what is still missing when it ends', async t => {
    const subject = await setup(t), resized: number[] = [], first = deferred<void>();
    subject.setGrowBy(delta => { resized.push(delta); return resized.length === 1 ? first.promise : Promise.resolve(); });
    subject.warningBox.offsetHeight = 30;
    subject.field().onChange(tooLong);
    subject.render();
    // The warning goes while the growth is under way: nothing is asked yet.
    subject.field().onChange({ target: { value: 'short' } });
    subject.render();
    assert.deepEqual(resized, [42]);
    first.resolve();
    await flush();
    assert.deepEqual(resized, [42, -42], 'the growth is taken back once it is over');
    await flush();
    assert.deepEqual(resized, [42, -42], 'and nothing more');
    subject.runtime.unmount(); await flush();
});

test('a window that cannot be resized only logs it: the warning shows and the line beside send says nothing went wrong', async t => {
    const subject = await setup(t), warned: unknown[] = [];
    vi.spyOn(console, 'warn').mockImplementation(message => { warned.push(message); });
    let asked = 0;
    subject.setGrowBy(() => { asked++; return Promise.reject(new Error('resizing is not allowed')); });
    subject.warningBox.offsetHeight = 30;
    subject.field().onChange(tooLong);
    const tree = subject.render();
    await flush();
    assert.deepEqual([asked, warned], [1, ['Quick chat window could not be resized']]);
    assert.ok(find(tree, node => node.type === 'p' && node.props.id !== undefined), 'the warning');
    const line = findIn(subject.render(), node => node.props?.className === 'actions').props.children[0];
    assert.deepEqual([line.props.role, line.props.children], ['status', 'quick_chat.hint']);
    subject.render();
    assert.equal(asked, 1, 'it is not asked again');
    subject.runtime.unmount(); await flush();
});
