import { useEffect, useRef, useState, type ComponentType, type CSSProperties, type PointerEvent, type SVGProps, type WheelEvent } from "react";
import { useI18n } from "@useI18n";
import { companionBridge, type CompanionBridge, type CompanionResources, type HandleLayout } from "../../logics/companion/bridge.ts";
import { actionFor, edgeAction, FEATURES, switchLabelKey, turnAction, WHEEL_HINT_SEEN, type CompanionStatus, type Feature } from "../../logics/companion/status.ts";
import {
    angleOf, baseRotation, centroid, corridor, dockAt, dockPlacement, EDGES, facesInward, innerHexagon, insideConvex, inwardAngle, inwardSide,
    indexAt, isEdge, keptTurns, nearestTurns, nextBeyond, placeFrom, placesBeyond, PLATE_SCALE, pointTriangle, polygon, roomFor, TURN, TURN_ENDS, turnOf,
    type Edge, type Placement, type Point, type TurnEnd,
} from "../../logics/companion/hexagram.ts";
import { MOTION_FAST, prefersReducedMotion } from "astarot-segal";
import MicSvg from "@images/mic.svg?react";
import TranslationSvg from "@images/translation.svg?react";
import TtsSpeakerSvg from "@images/tts_speaker.svg?react";
import VoiceConversionSvg from "@images/voice_conversion.svg?react";
import HeadphonesSvg from "@images/headphones.svg?react";
import ChatTranscribeSvg from "@images/chat_transcribe.svg?react";
import * as styles from "./CompanionHandle.css.ts";
import { FROM_X, FROM_Y } from "./CompanionHandle.css.ts";
import { useTauriListener } from "../../logics/common/useTauriListener.ts";
import { useLatestAsync } from "../../logics/common/useLatestAsync.ts";
import { MIC_MUTED_KEY } from "../../logics/voice/micMuted.ts";
import { keepRepaintingWhole } from "../../logics/common/wholeRepaint.ts";

// The tray companion's hexagram (the setting TRAY_COMPANION_HEXAGRAM, Issue #355): a magic
// circle around a hexagram, the shape of the ASTAROT symbol. It hides at a screen edge (the
// setting TRAY_COMPANION_EDGE). When the pointer comes near, the app shows this window and half
// of the hexagram comes out over the edge (src-tauri/src/companion.rs). The mouse wheel turns it
// a point at a time; three of its six triangles show at once, one for each of the main switches.
// Each triangle carries its feature's icon. A switch that is off has an Off-White triangle and
// icon; one that is on has a Lilac triangle and a Lilac icon (#536).
// Hovering one docks that feature out towards the middle of the screen; pressing the triangle, or
// its docked label, runs the main window's own switch (#536). A triangle lights up under the
// pointer; a label says that it is switching until the main window answers, or that the request
// could not be sent; a switch that turns on or off flashes in its triangle. The first time the
// pointer brings the hexagram out, it says for a moment that the wheel turns it (#536, #1522).
// Hovering the hexagon in the middle docks out the common settings (the edge to hide at, the main
// window, the control panel). Hovering alone changes nothing. The window never takes the focus.
// A label never lies over the plate and stays inside the window, on any edge (#1500). When the
// pointer leaves, the hexagram slides back behind its edge as it came out, and its window hides
// once it has gone; the pointer coming back meanwhile brings it out again (#1500).
// Unturned, mic input, translation and text to speech face the screen at every edge; the hexagram
// keeps how far it was turned (TRAY_COMPANION_ROTATION). The two ends of the shown half of its
// outer ring turn it a point when pressed, and carry a Lilac dot while a switch turned away on
// their side is on. A mark in the middle says that pressing it opens the control panel (#1502).
// Its two rings take the colour of how much the app uses of the PC, and the common settings name
// the GPU memory it uses (#1924): amber once it is past the line left for VRChat, red once a
// memory is nearly full, as the main window's readout says.

// The hexagram's size (CSS px); the window around it is the app's (OUT_BESIDE, OUT_ALONG).
export const OPEN_RADIUS = 58;
const DOCK_DISTANCE = OPEN_RADIUS + 14;
// A wheel that spins fast turns the hexagram one point at a time.
export const TURN_EVERY_MS = 140;
// The pointer must rest on a triangle or the middle this long before its dock opens: on the way
// from the middle to the common settings it crosses a triangle, which must not take over.
export const AIM_MS = 180;
// While the common settings are open, a triangle on the way to them (the corridor, hexagram.ts)
// takes over only after the pointer has rested on it this long: a pause on the way is not a choice
// (#1500).
export const CORRIDOR_AIM_MS = 600;
// The plate's radius, and how far from the centre a docked label keeps (#1500).
const PLATE_RADIUS = OPEN_RADIUS * PLATE_SCALE;
const LABEL_CLEAR = PLATE_RADIUS + 4;
// The common settings dock out beyond the plate.
const MENU_DISTANCE = PLATE_RADIUS + 10;
// The common settings' card is never wider than this.
const MENU_WIDTH = 240;
// How long the hexagram takes to slide back behind its edge (the kit's fast motion), after which it
// tells the app that its window may hide (#1500).
export const RETRACT_MS = MOTION_FAST * 1000;
// How long after the last turn the hexagram asks the main window to keep how far it is turned: a
// spin of the wheel is kept once (#1502).
export const KEEP_TURNS_MS = 500;
// The two ends that turn the hexagram (#1502): on the outer ring, this far round from the
// screen's direction, and this far from the centre; the dot beside one that is lit, further out.
const END_ANGLE = 78;
const END_RADIUS = OPEN_RADIUS * 1.1;
const END_SIZE = 9;
const PIP_RADIUS = END_RADIUS + 12;
// How long a switch that turned on or off flashes in its triangle (#536).
export const FLASH_MS = 800;
// A pressed label says that it is switching until the main window answers, at most this long: a
// switch that cannot change (its main switch says why) answers nothing.
export const ASK_MS = 4000;
// How long a label says that its request could not be sent.
export const FAILED_MS = 3000;
// How long the hexagram says, the first time it comes out, that the wheel turns it.
export const HINT_MS = 5000;
// After a failed read of what the app uses, how long until it reads again, at most so many times in
// a row: the main window tells it only when the figure or the level changes, which can be minutes
// (#1924), so a read that failed would leave the figure and the rings' colour as they were.
export const RESOURCES_RETRY_MS = 2000;
export const RESOURCES_RETRIES = 5;

// What is docked out: one of the six switches, or the common settings of the middle.
type Docked = Feature | "common";
// A label pressed and waiting, or one whose request failed; the id tells a later press apart.
type Mark = { feature: Feature; id: number };
// A switch that turned on or off, flashing in its triangle.
type Flash = { to: "on" | "off"; id: number };

// The same icons as the main window's switches, one in each triangle (#536). They stay upright
// while the hexagram turns, and they are Lilac while the feature is on, Off-White while it is off.
export const FEATURE_ICONS: Record<Feature, ComponentType<SVGProps<SVGSVGElement>>> = {
    mic: MicSvg,
    translation: TranslationSvg,
    tts: TtsSpeakerSvg,
    rvc: VoiceConversionSvg,
    listening: HeadphonesSvg,
    ocr: ChatTranscribeSvg,
};
// The icon's size (CSS px): it stays inside its triangle's inscribed circle.
export const ICON_SIZE = 13;
// The dark rim around the plate (#1500), as far out as this many times the plate's radius.
const HALO_ID = "companion-halo";
const HALO_SCALE = 1.12;
// The middle's mark (#1502): three short lines, this far into the screen from the centre.
const GLYPH_DISTANCE = 14;
const GLYPH_HALF = 5;
const GLYPH_GAP = 3.5;

// The same words as the main window's switches.

export const CompanionHandle = ({ bridge = companionBridge }: { bridge?: CompanionBridge }) => {
    const { t, i18n } = useI18n();
    const [status, setStatus] = useState<CompanionStatus | null>(null);
    const [resources, setResources] = useState<CompanionResources | null>(null);
    const [layout, setLayout] = useState<HandleLayout | null>(null);
    const [turns, setTurns] = useState(0);
    // The hexagram was turned here and its turns are still to be kept (#1502).
    const turnedHere = useRef(false);
    // The pointer is on the hexagon in the middle: its mark brightens.
    const [onMiddle, setOnMiddle] = useState(false);
    const [docked, setDocked] = useState<Docked | null>(null);
    const [asking, setAsking] = useState<Mark | null>(null);
    const [failed, setFailed] = useState<Mark | null>(null);
    const [flash, setFlash] = useState<Partial<Record<Feature, Flash>>>({});
    const [hint, setHint] = useState(false);
    const told = useRef(false);
    const lastStatus = useRef<CompanionStatus | null>(null);
    // How far it was turned when it was last shown, as the settings keep it (#1502): it comes out as
    // the user left it, and the star turns the short way to a value kept elsewhere.
    const keptTurnsNow = typeof status?.turns === "number" ? keptTurns(status.turns) : null;
    useEffect(() => {
        if (keptTurnsNow === null || turnedHere.current) return;
        setTurns(current => (keptTurns(current) === keptTurnsNow ? current : nearestTurns(current, keptTurnsNow)));
    }, [keptTurnsNow]);
    useEffect(() => {
        if (!turnedHere.current) return undefined;
        const timer = setTimeout(() => {
            turnedHere.current = false;
            bridge.request(turnAction(turns)).catch(error => console.warn("Companion turns could not be kept", error));
        }, KEEP_TURNS_MS);
        return () => clearTimeout(timer);
    }, [turns, bridge]);
    const nextId = useRef(0);
    const timers = useRef(new Set<ReturnType<typeof setTimeout>>());
    const later = (ms: number, then: () => void) => {
        const timer = setTimeout(() => { timers.current.delete(timer); then(); }, ms);
        timers.current.add(timer);
    };
    const lastTurn = useRef(0);
    const aimTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const unaim = () => {
        if (aimTimer.current !== null) clearTimeout(aimTimer.current);
        aimTimer.current = null;
    };
    const aim = (target: Docked, wait = AIM_MS) => {
        unaim();
        aimTimer.current = setTimeout(() => { aimTimer.current = null; setDocked(target); }, wait);
    };
    // The common settings' card, while it is open, and where the pointer last was on the hexagon in
    // the middle: the way between them is worked out from these (#1500).
    const menuBox = useRef<HTMLDivElement | null>(null);
    const lastOnCore = useRef<Point | null>(null);
    useEffect(() => () => {
        unaim();
        for (const timer of timers.current) clearTimeout(timer);
    }, []);

    // What changed between two states the main window published: a switch that turned on or
    // off flashes, and a pressed label whose switch moved (on, off or waiting) has its answer.
    const answered = (before: CompanionStatus, next: CompanionStatus) => {
        const flipped = FEATURES.filter(feature => before[feature].on !== next[feature].on);
        const moved = FEATURES.filter(feature => flipped.includes(feature) || before[feature].pending !== next[feature].pending);
        if (moved.length > 0) setAsking(current => (current && moved.includes(current.feature) ? null : current));
        if (flipped.length === 0) return;
        const id = ++nextId.current;
        setFlash(current => ({ ...current, ...Object.fromEntries(flipped.map(feature => [feature, { to: next[feature].on ? "on" : "off", id }])) }));
        later(FLASH_MS, () => setFlash(current => Object.fromEntries(Object.entries(current).filter(([, value]) => value.id !== id))));
    };
    // The state and the place are read again each time the main window says they changed. Of reads
    // that cross, the newest has the last word: an older state that answered last put switches
    // back that had already turned (#1337). The first reads wait for the listeners, so no change is
    // missed in between.
    const statusReads = useLatestAsync(), layoutReads = useLatestAsync();
    const refresh = () => statusReads.run(() => bridge.status(), async (next, current) => {
        if (next.language !== i18n.language) await i18n.changeLanguage(next.language);
        if (!current()) return;
        setStatus(next);
        const before = lastStatus.current;
        lastStatus.current = next;
        if (before) answered(before, next);
    }, error => console.warn("Companion hexagram could not read the state", error));
    const place = () => layoutReads.run(() => bridge.layout(), next => {
        setLayout(next);
        if (!next.out || next.leaving) setDocked(null);
    }, error => console.warn("Companion hexagram could not read its place", error));
    // Without a listener the hexagram never reads what it follows; the console says so (#1645 ★2).
    useTauriListener(bridge.onChanged, refresh, { onReady: () => { void refresh(); },
        onError: error => console.warn("Companion hexagram could not listen for changes to the state", error) });
    useTauriListener(bridge.onLayout, place, { onReady: () => { void place(); },
        onError: error => console.warn("Companion hexagram could not listen for changes to its place", error) });
    // What the app uses of the PC (#1924), sent apart from the state: it changes every few seconds.
    // A read that fails is tried again a few times (RESOURCES_RETRY_MS).
    const resourceReads = useLatestAsync();
    const resourceFailures = useRef(0);
    const readResources = (): Promise<void> => resourceReads.run(() => bridge.resources(), next => {
        resourceFailures.current = 0;
        setResources(next);
    }, error => {
        console.warn("Companion hexagram could not read what the app uses", error);
        resourceFailures.current += 1;
        if (resourceFailures.current <= RESOURCES_RETRIES) later(RESOURCES_RETRY_MS, () => { void readResources(); });
    });
    useTauriListener(bridge.onResources, readResources, { onReady: () => { void readResources(); },
        onError: error => console.warn("Companion hexagram could not listen for what the app uses", error) });

    // A press on a switch's label: the main window runs its own switch. Until it answers, the label
    // says that it is switching and cannot be pressed again; a request that could not be sent says so.
    const press = (target: Feature, blocked: boolean) => {
        const id = ++nextId.current;
        setFailed(current => (current?.feature === target ? null : current));
        // A greyed-out switch does not change: the main window says why (#562).
        if (!blocked) {
            setAsking({ feature: target, id });
            later(ASK_MS, () => setAsking(current => (current?.id === id ? null : current)));
        }
        bridge.request(actionFor(target)).catch(error => {
            console.warn("Companion request failed", error);
            setAsking(current => (current?.id === id ? null : current));
            setFailed({ feature: target, id });
            later(FAILED_MS, () => setFailed(current => (current?.id === id ? null : current)));
        });
    };

    // The first time the pointer brings it out (the main window keeps whether it has, #536), it
    // says that the wheel turns it, for a moment; the wheel or a docked label ends it sooner. It is
    // said once in a run even before the main window has kept it. Out for a moment on its own
    // (#1502: turned on, moved, or "Check position"), it says it too, but that does not count
    // (#1522): turning the hexagram on always brings it out so, while the user looks at the settings,
    // and the hint was used up there before the user ever brought it out. Turning it counts: the
    // wheel has been found.
    const out = layout?.out === true;
    const peek = layout?.peek === true;
    const untold = status?.hinted === false;
    const hintShown = useRef(0);
    const keepTold = () => {
        if (told.current) return;
        told.current = true;
        bridge.request(WHEEL_HINT_SEEN).catch(error => console.warn("Companion hint could not be kept", error));
    };
    useEffect(() => {
        if (!out) { setHint(false); return; }
        if (!untold || told.current) return;
        if (!peek) keepTold();
        setHint(true);
        // A hint said while out on its own may still wait to go when the pointer brings it out: only
        // the latest one hides it.
        const shown = ++hintShown.current;
        later(HINT_MS, () => { if (hintShown.current === shown) setHint(false); });
    }, [out, peek, untold, bridge]);

    // Leaving (#1500): the hexagram slides back behind its edge, then tells the app that its window
    // may hide. With reduced motion it does not slide, and tells at once; the app hides the window
    // on its own should the page say nothing.
    const leaving = out && layout?.leaving === true;
    useEffect(() => {
        if (!leaving) return undefined;
        setHint(false);
        const gone = () => { bridge.retracted().catch(error => console.warn("Companion hexagram could not go in", error)); };
        if (prefersReducedMotion()) { gone(); return undefined; }
        const timer = setTimeout(gone, RETRACT_MS);
        return () => clearTimeout(timer);
    }, [leaving, bridge]);

    // WebKitGTK 2.54 without the GPU keeps only the last change of a transparent window, as this one
    // always is: when the app's shell says so, the page draws itself whole on every frame while it
    // is out (wholeRepaint.ts).
    useEffect(() => (out ? keepRepaintingWhole() : undefined), [out]);

    if (!layout?.out) return null;
    const edge: Edge = isEdge(layout.edge) ? layout.edge : "right";
    const rotation = baseRotation(edge) + TURN * turns;
    const side = inwardSide(edge);
    const ready = status?.ready === true;

    // Turns the hexagram `step` points: the wheel, or a press on an end of the ring (#1502).
    const turnBy = (step: number) => {
        if (untold) keepTold();
        turnedHere.current = true;
        setTurns(value => value + step);
        setDocked(null);
        setHint(false);
    };
    const turn = (event: WheelEvent) => {
        if (event.deltaY === 0) return;
        const now = Date.now();
        if (now - lastTurn.current < TURN_EVERY_MS) return;
        lastTurn.current = now;
        turnBy(Math.sign(event.deltaY));
    };
    // The switches turned away beyond the edge that are on: a dot on their side's end of the ring
    // says so, and the hexagram's name with them (#1502, decision 7).
    const placeOf = (feature: Feature) => placeFrom(FEATURES.indexOf(feature), rotation, edge);
    const hiddenOn = FEATURES.filter(feature => !facesInward(angleOf(FEATURES.indexOf(feature), rotation), edge) && status?.[feature]?.on === true);
    const lit = (end: TurnEnd) => hiddenOn.some(feature => placesBeyond(end).includes(placeOf(feature)));
    const nextOn = (end: TurnEnd) => FEATURES[indexAt(nextBeyond(end), rotation, edge)];
    const groupLabel = hiddenOn.length > 0
        ? t("companion.hidden_on", { names: hiddenOn.map(feature => t(switchLabelKey(feature))).join(t("companion.list_separator")) })
        : "ASTAROT";

    const feature = docked && docked !== "common" ? docked : null;
    const dockAngle = feature ? angleOf(FEATURES.indexOf(feature), rotation) : inwardAngle(edge);
    const dock = feature ? dockPlacement(DOCK_DISTANCE, dockAngle, edge, LABEL_CLEAR) : null;
    // What a label or the card may take of the window (#1500): the app says the window's size; a
    // label wraps its state under its name where one line does not fit.
    const centre = { x: layout.x, y: layout.y };
    const sized = layout.width > 0 && layout.height > 0;
    const room = (placement: Placement) => sized ? roomFor(placement, centre, { width: layout.width, height: layout.height }) : null;
    const dockRoom = dock ? room(dock) : null;
    const dockState = feature && status ? status[feature] : null;
    const waiting = (target: Feature) => status?.[target]?.pending === true || asking?.feature === target;
    const dockWord = !feature || !dockState ? "companion.off"
        : failed?.feature === feature ? "companion.failed"
        : dockState.blocked ? "companion.unavailable_press"
        : waiting(feature) ? "companion.switching"
        : dockState.on ? (dockState.muted === true ? MIC_MUTED_KEY : "companion.on") : "companion.off";
    const menu = docked === "common" ? dockAt(MENU_DISTANCE, inwardAngle(edge), side) : null;
    const menuRoom = menu ? room(menu) : null;
    const hintAt = dockAt(MENU_DISTANCE, inwardAngle(edge), side);
    // While the common settings are open, a triangle on the way to them waits longer (#1500).
    const aimWait = (event?: PointerEvent) => {
        const card = menuBox.current?.getBoundingClientRect();
        const from = lastOnCore.current;
        if (docked !== "common" || !card || !from || !event) return AIM_MS;
        return insideConvex({ x: event.clientX, y: event.clientY }, corridor(from, card)) ? CORRIDOR_AIM_MS : AIM_MS;
    };
    const onCore = (event?: PointerEvent) => { if (event) lastOnCore.current = { x: event.clientX, y: event.clientY }; };
    const slide = (angle: number) => ({
        // It slides out from the hexagram, along the direction it opens to.
        [FROM_X]: `${-Math.cos((angle * Math.PI) / 180) * 14}px`,
        [FROM_Y]: `${-Math.sin((angle * Math.PI) / 180) * 14}px`,
    });
    const ask = (action: Parameters<CompanionBridge["request"]>[0]) =>
        bridge.request(action).catch(error => console.warn("Companion request failed", error));
    const togglePanel = () => bridge.togglePanel().catch(error => console.warn("Companion panel could not be opened", error));
    const centreLabel = t("companion.handle");

    return (
        <div className={styles.root} data-edge={edge} data-leaving={leaving} onWheel={turn}>
            <svg className={styles.canvas} role="group" aria-label={groupLabel}>
                <defs>
                    {/* A dark rim just outside the plate, fading out: the circle keeps its edge over a
                        bright game or a white window (#1500). A gradient, not a filter, so every
                        webview draws it alike. */}
                    <radialGradient id={HALO_ID}>
                        <stop offset="0.86" stopColor={styles.HALO} stopOpacity="0" />
                        <stop offset="0.9" stopColor={styles.HALO} stopOpacity="0.55" />
                        <stop offset="1" stopColor={styles.HALO} stopOpacity="0" />
                    </radialGradient>
                </defs>
                <g style={{ transform: `translate(${layout.x}px, ${layout.y}px)` }}>
                    <g className={styles.retract}>
                        <g className={styles.arrive}>
                            <circle className={styles.halo} r={PLATE_RADIUS * HALO_SCALE} fill={`url(#${HALO_ID})`} />
                            <circle className={styles.plate} r={PLATE_RADIUS} />
                            <circle className={styles.ring} r={OPEN_RADIUS * 1.18} data-usage-level={resources?.level ?? undefined} />
                            <circle className={styles.ring} r={OPEN_RADIUS * 1.06} data-usage-level={resources?.level ?? undefined} />
                            <g className={styles.star} style={{ transform: `rotate(${rotation}deg)` }}>
                                {FEATURES.map((feature, index) => {
                                    const value = status?.[feature];
                                    const shown = facesInward(angleOf(index, rotation), edge);
                                    const triangle = pointTriangle(OPEN_RADIUS, index);
                                    const middle = centroid(triangle);
                                    const Icon = FEATURE_ICONS[feature];
                                    return (
                                        <g key={feature}>
                                            <polygon className={styles.point} points={polygon(triangle)}
                                                data-on={value?.on === true} data-pending={waiting(feature)} data-blocked={value?.blocked === true}
                                                data-docked={docked === feature} data-shown={shown} data-flash={flash[feature]?.to}
                                                aria-label={t(switchLabelKey(feature))} aria-hidden={!shown}
                                                onPointerEnter={event => { if (shown) aim(feature, aimWait(event)); }} onPointerLeave={unaim}
                                                onClick={() => {
                                                    // A press switches it, as its label does, and docks the label to say so.
                                                    if (!shown) return;
                                                    unaim();
                                                    setDocked(feature);
                                                    if (ready && !waiting(feature)) press(feature, value?.blocked === true);
                                                }} />
                                            {/* What the triangle is, and whether it is on, without docking it out (#536). */}
                                            <g transform={`translate(${middle.x} ${middle.y})`}>
                                                <g className={styles.icon} data-feature={feature} data-on={value?.on === true}
                                                    data-pending={waiting(feature)} data-blocked={value?.blocked === true} data-shown={shown}
                                                    data-flash={flash[feature]?.to}
                                                    style={{ transform: `rotate(${-rotation}deg)` }}>
                                                    {/* The triangle carries the name; the picture adds nothing to read. */}
                                                    <Icon x={-ICON_SIZE / 2} y={-ICON_SIZE / 2} width={ICON_SIZE} height={ICON_SIZE} aria-hidden="true" focusable="false" />
                                                </g>
                                            </g>
                                        </g>
                                    );
                                })}
                                <polygon className={styles.core} points={polygon(innerHexagon(OPEN_RADIUS))} role="button"
                                    aria-label={centreLabel} aria-haspopup="menu"
                                    onPointerEnter={event => { onCore(event); setOnMiddle(true); aim("common"); }} onPointerMove={onCore}
                                    onPointerLeave={() => { setOnMiddle(false); unaim(); }}
                                    onClick={togglePanel}>
                                    <title>{centreLabel}</title>
                                </polygon>
                                {/* The outline of a switch that is on, drawn over the rest of the star: the hexagon in
                                    the middle and the neighbouring triangles draw their own outlines on the same lines,
                                    and no edge of a triangle that is on may show their colour (#536). Unnamed, it is
                                    not read; the triangle under it carries the name. */}
                                {FEATURES.map((feature, index) => {
                                    const value = status?.[feature];
                                    return (
                                        <polygon key={feature} className={styles.outline} points={polygon(pointTriangle(OPEN_RADIUS, index))}
                                            data-outline={feature} data-on={value?.on === true} data-pending={waiting(feature)}
                                            data-blocked={value?.blocked === true} data-docked={docked === feature}
                                            data-shown={facesInward(angleOf(index, rotation), edge)} />
                                    );
                                })}
                            </g>
                            {/* The mark of the middle, upright and on the screen's half of the hexagon: pressing
                                the middle opens the control panel (#1502, decision 8). The hexagon carries the
                                name; the mark, unnamed, adds nothing to read and takes no pointer. */}
                            <g className={styles.glyph} data-lit={onMiddle}
                                transform={`translate(${dockAt(GLYPH_DISTANCE, inwardAngle(edge), side).at.x} ${dockAt(GLYPH_DISTANCE, inwardAngle(edge), side).at.y})`}>
                                {[-GLYPH_GAP, 0, GLYPH_GAP].map(y => <line key={y} x1={-GLYPH_HALF} x2={GLYPH_HALF} y1={y} y2={y} />)}
                            </g>
                            {/* The two ends of the shown half of the outer ring: each turns the hexagram a point
                                towards the switches turned away on its side, and carries a Lilac dot while one
                                of them is on (#1502, decisions 7 and 8). */}
                            {TURN_ENDS.map(end => {
                                const angle = inwardAngle(edge) + END_ANGLE * end;
                                const { at } = dockAt(END_RADIUS, angle, side);
                                const { at: pip } = dockAt(PIP_RADIUS, angle, side);
                                const next = nextOn(end);
                                const name = t(switchLabelKey(next));
                                // The chevron points along the ring, the way the switches move when pressed.
                                const towards = angle - 90 * end;
                                return (
                                    <g key={end} data-turn-end={end} data-lit={lit(end)}>
                                        <circle className={styles.turnEnd} cx={at.x} cy={at.y} r={END_SIZE} role="button"
                                            aria-label={t(status?.[next]?.on ? "companion.turn_to_on" : "companion.turn_to", { name })}
                                            onClick={() => turnBy(turnOf(end))}>
                                            <title>{t(status?.[next]?.on ? "companion.turn_to_on" : "companion.turn_to", { name })}</title>
                                        </circle>
                                        <path className={styles.chevron} d="M -2 -3.5 L 2 0 L -2 3.5"
                                            transform={`translate(${at.x} ${at.y}) rotate(${towards})`} />
                                        {lit(end) && <circle className={styles.pip} cx={pip.x} cy={pip.y} r={3} />}
                                    </g>
                                );
                            })}
                        </g>
                    </g>
                </g>
            </svg>
            {feature && dock && (
                <button key={`${feature}-${rotation}`} type="button" className={styles.dock} data-side={dock.side}
                    aria-pressed={dockState?.on === true} disabled={!ready || waiting(feature)}
                    aria-disabled={dockState?.blocked === true || undefined} data-blocked={dockState?.blocked === true}
                    style={{ left: `${layout.x + dock.at.x}px`, top: `${layout.y + dock.at.y}px`, ...slide(dockAngle),
                        ...(dockRoom ? { maxWidth: `${dockRoom.width}px` } : {}) } as CSSProperties}
                    onClick={() => press(feature, dockState?.blocked === true)}>
                    <span className={styles.dockLabel}>{t(switchLabelKey(feature))}</span>
                    <span className={styles.dockState} data-failed={failed?.feature === feature}>{t(dockWord)}</span>
                </button>
            )}
            {hint && !docked && (
                <p className={styles.hint} data-side={hintAt.side} role="status"
                    style={{ left: `${layout.x + hintAt.at.x}px`, top: `${layout.y + hintAt.at.y}px`, ...slide(inwardAngle(edge)) } as CSSProperties}>
                    {t("companion.wheel_hint")}
                </p>
            )}
            {menu && (
                <div key={`common-${edge}`} ref={menuBox} className={styles.menu} data-side={menu.side} role="group"
                    aria-label={t("companion.common.title")}
                    style={{ left: `${layout.x + menu.at.x}px`, top: `${layout.y + menu.at.y}px`, ...slide(inwardAngle(edge)),
                        ...(menuRoom ? { maxWidth: `${Math.min(MENU_WIDTH, menuRoom.width)}px`, maxHeight: `${menuRoom.height}px` } : {}) } as CSSProperties}>
                    <p className={styles.menuTitle}>{t("companion.common.title")}</p>
                    {/* What the app uses of the PC now (#1924): the figure, and the level in words as
                        well as in the rings' colour. */}
                    {resources && resources.value !== "" && (
                        <p className={styles.resources} data-usage-level={resources.level ?? undefined}>
                            <span className={styles.menuLabel}>{t("resource_usage.title")}</span>
                            <span className={styles.resourceFigure}>
                                {resources.value}{resources.level && ` · ${t(`resource_usage.level.${resources.level}`)}`}
                            </span>
                        </p>
                    )}
                    <div className={styles.menuRow} role="group" aria-label={t("companion.common.edge")}>
                        <span className={styles.menuLabel}>{t("companion.common.edge")}</span>
                        <span className={styles.edges}>
                            {EDGES.map(value => (
                                <button key={value} type="button" className={styles.edge} aria-pressed={value === edge}
                                    onClick={() => { if (value !== edge) void ask(edgeAction(value)); }}>
                                    {t(`config_page.appearance.tray_companion_edge.${value}`)}
                                </button>
                            ))}
                        </span>
                    </div>
                    <button type="button" className={styles.menuItem} onClick={() => ask("open_main")}>{t("companion.open_main")}</button>
                    <button type="button" className={styles.menuItem} onClick={() => ask("open_settings")}>{t("companion.open_settings")}</button>
                    <button type="button" className={styles.menuItem} onClick={togglePanel}>{t("companion.menu_panel")}</button>
                </div>
            )}
        </div>
    );
};
