import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { useI18n } from '@useI18n';
import { quickChatBridge } from '../../logics/quickChat/bridge';
import type { QuickChatContext } from '../../logics/quickChat/bridge';
import { CHATBOX_MAX_LENGTH, chatboxOverflowLength } from '../../logics/common/chatboxLength';
import { applyThemeTokens, themeSetting, themeTokens } from '../../logics/theme/themes.ts';
import { startupTheme } from '../../logics/theme/startupTheme.ts';
import { on, useTauriListeners } from '../../logics/common/useTauriListener.ts';
import { useLatestAsync } from '../../logics/common/useLatestAsync.ts';
import * as styles from './QuickChat.css.ts';
import { Button, Textarea } from 'astarot-segal';

// The bridge to the main window. A host without a resizable window leaves out growBy.
export type QuickChatBridge = Omit<typeof quickChatBridge, 'growBy'> & Partial<Pick<typeof quickChatBridge, 'growBy'>>;

// The settings until the main window's first answer: Enter sends, and a sent message is cleared.
type Context = Partial<QuickChatContext> & Pick<QuickChatContext, 'enter_to_send' | 'clear_on_send'>;

export const QuickChat = ({ bridge = quickChatBridge }: { bridge?: QuickChatBridge }) => {
    const { t, i18n } = useI18n();
    const [value, setValue] = useState(''), [pending, setPending] = useState(false), [error, setError] = useState<string | null>(null);
    const [context, setContext] = useState<Context>({ enter_to_send: true, clear_on_send: true });
    const field = useRef<HTMLTextAreaElement>(null), composing = useRef(false), sending = useRef(false);
    const lengthWarningId = useId(), overflowLength = chatboxOverflowLength(value);
    const container = useRef<HTMLElement>(null), warning = useRef<HTMLParagraphElement>(null), grown = useRef(0), isOverflowing = overflowLength !== null;
    // Until the main window's first answer, the theme the shell gave the page (#1259).
    const savedTheme = JSON.stringify(context.theme ?? startupTheme() ?? null);
    useLayoutEffect(() => {
        // This document has its own root. Font names stay a single CSS string,
        // with the local Noto/system fallbacks supplied by root.css.
        if (context.ui_scaling !== undefined) {
            document.documentElement.style.setProperty('font-size', `${62.5 * context.ui_scaling / 100}%`);
            document.documentElement.style.setProperty('--font_family', JSON.stringify(context.font_family));
        }
    }, [context.ui_scaling, context.font_family]);
    useLayoutEffect(() => {
        applyThemeTokens(document.documentElement.style, themeTokens(themeSetting(JSON.parse(savedTheme))));
    }, [savedTheme]);
    // The warning gets room below the field: grow the window by its height and
    // shrink back when it goes, so the field itself never gets smaller. grown counts a resize only
    // once it succeeds (#1648): after a failed one, the warning going away asks for nothing. One
    // resize at a time; when it ends, the next starts from what the window has grown by.
    const wanted = useRef(0), resizing = useRef(false);
    const resize = (growBy: NonNullable<QuickChatBridge['growBy']>) => {
        const height = wanted.current, delta = height - grown.current;
        if (!delta || resizing.current) return;
        resizing.current = true;
        growBy(delta).then(() => { grown.current = height; resizing.current = false; resize(growBy); },
            error => { resizing.current = false; console.warn('Quick chat window could not be resized', error); });
    };
    useLayoutEffect(() => {
        const height = isOverflowing && warning.current && container.current
            ? warning.current.offsetHeight + parseFloat(getComputedStyle(container.current).rowGap || '0') : 0;
        const delta = height - grown.current;
        wanted.current = height;
        if (!delta || !bridge.growBy) return;
        resize(bridge.growBy);
    }, [isOverflowing, bridge, context.ui_scaling, context.font_family]);
    // Of context reads that cross, the newest has the last word. A focus asked for by any of them
    // waits for the newest one's answer.
    const reads = useLatestAsync(), focusRequested = useRef(false);
    const refresh = (focusInput = false) => {
        focusRequested.current ||= focusInput;
        return reads.run(() => bridge.context(), async (next, current) => {
            setContext(next);
            await i18n.changeLanguage(next.language);
            if (focusRequested.current && current()) {
                focusRequested.current = false;
                field.current?.focus();
            }
        }, () => setError('quick_chat_not_ready'));
    };
    const focus = () => refresh(true);
    // Notifications carry no context; read it through the validated command, once both listeners are in place.
    useTauriListeners([on(bridge.onOpen, focus), on(bridge.onContextChanged, () => refresh())],
        { onReady: () => { void focus(); }, onError: () => setError('quick_chat_not_ready') });
    const latestFocus = useRef(focus);
    latestFocus.current = focus;
    useEffect(() => {
        const focusWindow = () => { void latestFocus.current(); };
        window.addEventListener('focus', focusWindow);
        return () => window.removeEventListener('focus', focusWindow);
    }, []);
    const submit = async () => {
        if (sending.current || composing.current || !value.trim()) return;
        sending.current = true; setPending(true); setError(null);
        // An unanswered handoff stays pending: never retry or clear a possibly sent message.
        const timer = setTimeout(() => setError('quick_chat_unconfirmed'), 5000);
        try {
            const ok = await bridge.submit({ id: crypto.randomUUID(), message: value });
            if (ok) { if (context.clear_on_send) setValue(''); setError(null); }
            else setError('quick_chat_not_ready');
        } catch (error) {
            const code = String(error);
            setError(['quick_chat_not_ready', 'quick_chat_busy'].includes(code) ? code : 'quick_chat_not_ready');
        } finally { clearTimeout(timer); sending.current = false; setPending(false); field.current?.focus(); }
    };
    return <main ref={container} className={styles.container} onKeyDown={event => {
        if (event.key === 'Escape' && !composing.current && !event.nativeEvent.isComposing && event.keyCode !== 229) {
            event.preventDefault();
            bridge.hide().catch(() => setError('quick_chat_not_ready'));
        }
    }}>
        <Textarea ref={field} fill className={styles.field} aria-label={t('quick_chat.message')} placeholder={t('studio.message_placeholder')} value={value} readOnly={pending}
            aria-describedby={overflowLength !== null ? lengthWarningId : undefined}
            onChange={event => { setValue(event.target.value); setError(null); }}
            onCompositionStart={() => { composing.current = true; }} onCompositionEnd={() => { composing.current = false; }}
            onKeyDown={event => {
                if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === 'Enter' && !event.shiftKey && context.enter_to_send) { event.preventDefault(); if (!event.repeat) submit(); }
            }} />
        {isOverflowing && <p ref={warning} id={lengthWarningId} className={styles.length_warning}>
            <span role="status">{t('studio.chatbox_too_long', { max: CHATBOX_MAX_LENGTH })}</span>
            <span className={styles.length_count}>{t('studio.chatbox_length', { length: overflowLength, max: CHATBOX_MAX_LENGTH })}</span>
        </p>}
        <div className={styles.actions}>
            <span role={error ? 'alert' : 'status'}>{error ? t(`quick_chat.${error}`) : pending ? t('quick_chat.sending') : t(context.enter_to_send ? 'quick_chat.hint' : 'quick_chat.hint_enter_newline')}</span>
            <Button tone="primary" className={styles.send} disabled={pending || !value.trim()} onClick={submit}>{t('quick_chat.send')}</Button>
        </div>
    </main>;
};
