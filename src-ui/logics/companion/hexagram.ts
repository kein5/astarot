// The tray companion's hexagram: a magic circle around a hexagram, the shape of the ASTAROT symbol
// (docs/brand/astarot). Each of the six triangles at the star's points stands for one of the main
// switches; hovering one docks that feature out beyond its point, towards the middle of the screen.
//
// A hexagram of circumradius R is two equilateral triangles. Its points are at -90°, -30°, 30°,
// 90°, 150° and 210° (clockwise from the top, y down); the two triangles cross on a hexagon of
// circumradius R/√3 whose corners lie halfway between the points. Each point's triangle is the
// tip and the two hexagon corners beside it.

export type Point = { readonly x: number; readonly y: number };
export type Side = "top" | "right" | "bottom" | "left";

const toRadians = (degrees: number) => (degrees * Math.PI) / 180;
const at = (radius: number, degrees: number): Point => ({
    x: round(radius * Math.cos(toRadians(degrees))),
    y: round(radius * Math.sin(toRadians(degrees))),
});
// Path data stays short and stable; the drawing is never finer than this.
const round = (value: number) => Math.round(value * 1000) / 1000 + 0;

// The angle of the point that stands for the index-th feature, clockwise from the top.
export const pointAngle = (index: number): number => -90 + 60 * index;

// The triangle at the index-th point, about the centre (0, 0): tip, then the two corners.
export const pointTriangle = (radius: number, index: number): readonly [Point, Point, Point] => {
    const angle = pointAngle(index), inner = radius / Math.sqrt(3);
    return [at(radius, angle), at(inner, angle - 30), at(inner, angle + 30)];
};

// The middle of a triangle (its centroid): where a feature's icon sits in its triangle (#536).
export const centroid = (points: readonly Point[]): Point => ({
    x: round(points.reduce((sum, { x }) => sum + x, 0) / points.length),
    y: round(points.reduce((sum, { y }) => sum + y, 0) / points.length),
});

// The hexagon in the middle, where the two triangles cross.
export const innerHexagon = (radius: number): readonly Point[] =>
    Array.from({ length: 6 }, (_, index) => at(radius / Math.sqrt(3), -60 + 60 * index));

export const polygon = (points: readonly Point[]): string => points.map(({ x, y }) => `${x},${y}`).join(" ");

// The screen edge the hexagram hides at (TRAY_COMPANION_EDGE). Out, its centre is on the edge, so
// only the half towards the screen shows.
export const EDGES = ["right", "left", "top", "bottom"] as const;
export type Edge = (typeof EDGES)[number];
export const isEdge = (value: unknown): value is Edge => (EDGES as readonly unknown[]).includes(value);

// The direction from the edge into the screen, and the side a docked label grows to: towards the
// middle of the screen.
const INWARD: Record<Edge, number> = { right: 180, left: 0, top: 90, bottom: -90 };
const INWARD_SIDE: Record<Edge, Side> = { right: "left", left: "right", top: "bottom", bottom: "top" };
export const inwardSide = (edge: Edge): Side => INWARD_SIDE[edge];
export const inwardAngle = (edge: Edge): number => INWARD[edge];

// One turn of the wheel turns the hexagram by one point.
export const TURN = 60;

// The point that faces straight into the screen, unturned: the second switch (translation), so that
// the first three (mic input, translation and text to speech, the ones used most) show at every
// edge (#1502, decision 7). Before, the right edge showed the voice changer, listening and chat
// reading first.
export const FACING_INDEX = 1;

// The rotation that points the FACING_INDEX-th triangle straight into the screen, so that three
// whole triangles show (that one and its two neighbours) and three hide beyond the edge.
export const baseRotation = (edge: Edge): number => (((INWARD[edge] - pointAngle(FACING_INDEX)) % 360) + 360) % 360;

// The turns, kept as 0 to 5 (TRAY_COMPANION_ROTATION), of a hexagram turned `turns` points.
export const keptTurns = (turns: number): number => ((Math.round(turns) % 6) + 6) % 6;

// The turns nearest `current` that leave the hexagram as `kept` says: the star turns the short way
// to it, not round the circle.
export const nearestTurns = (current: number, kept: number): number => {
    const step = (((kept - current) % 6) + 6) % 6;
    return step > 3 ? current + step - 6 : current + step;
};

// Where the index-th point is, counted in points clockwise from the one facing straight into the
// screen: 0 faces the screen, 1 and 5 show beside it, 2, 3 and 4 are turned away beyond the edge.
export const placeFrom = (index: number, rotation: number, edge: Edge): number =>
    ((Math.round((angleOf(index, rotation) - INWARD[edge]) / TURN) % 6) + 6) % 6;

// The index of the point at `place` (placeFrom's inverse). The points keep their order round the
// hexagram, so each place has one point: the place counted back from the place of the first point.
export const indexAt = (place: number, rotation: number, edge: Edge): number =>
    (((place - placeFrom(0, rotation, edge)) % 6) + 6) % 6;

// The two ends of the shown half of the outer ring, where the hexagram is turned by a press
// (#1502, decision 8): `side` +1 is clockwise of the screen's direction, -1 the other way. A press
// on the +1 end turns the hexagram back a point (-1 turns), bringing the switch turned away on that
// side (place 2) into view; the -1 end, the other way (place 4). The one opposite (place 3) is two
// presses away from either end.
export const TURN_ENDS = [1, -1] as const;
export type TurnEnd = (typeof TURN_ENDS)[number];
export const turnOf = (end: TurnEnd): number => -end;
export const placesBeyond = (end: TurnEnd): readonly number[] => (end === 1 ? [2, 3] : [4, 3]);
export const nextBeyond = (end: TurnEnd): number => (end === 1 ? 2 : 4);

// The angle of the index-th point after the hexagram has turned by `rotation`.
export const angleOf = (index: number, rotation: number): number => pointAngle(index) + rotation;

const difference = (a: number, b: number) => Math.abs(((((a - b) % 360) + 540) % 360) - 180);

// The point shows whole, on the screen's side of the edge.
export const facesInward = (angle: number, edge: Edge): boolean => difference(angle, INWARD[edge]) <= TURN + 0.5;

// Where a feature docks out: `distance` from the centre beyond its point, the label growing to
// `side` (towards the middle of the screen), so it leaves the hexagram instead of covering it.
export const dockAt = (distance: number, angle: number, side: Side): Placement =>
    ({ at: at(distance, angle), side });

export type Placement = { at: Point; side: Side };
export type Size = { width: number; height: number };

// The plate, the magic circle's disc, is this many times the star's radius (CompanionHandle.tsx;
// STAR_PLATE in src-tauri/src/companion.rs is OPEN_RADIUS times this).
export const PLATE_SCALE = 1.22;
// A docked label is at most this tall (CSS px): its name and, where the window leaves it too little
// room on one line, its state on a second line.
export const LABEL_HEIGHT = 52;
// The labels and the common settings keep this far inside the window's edges.
export const WINDOW_PAD = 6;

// Where a feature's label docks out so that no part of it lies over the plate (#1500). The point
// that faces straight into the screen docks as before: beyond its tip, growing towards the middle
// of the screen. The two beside it lean along the edge; at a top or bottom edge their labels grew
// into the screen from beyond their tips, back over the plate. Theirs grow sideways instead, away
// from the centre, and start far enough out that a label up to `height` tall keeps `clear` from
// the centre whatever its width.
export const dockPlacement = (distance: number, angle: number, edge: Edge, clear: number, height = LABEL_HEIGHT): Placement => {
    if (difference(angle, INWARD[edge]) < 1) return dockAt(distance, angle, inwardSide(edge));
    const { x, y } = at(distance, angle);
    const near = Math.max(0, Math.abs(y) - height / 2);
    const out = Math.max(Math.abs(x), Math.sqrt(Math.max(0, clear * clear - near * near)));
    return { at: { x: round(Math.sign(x) * out), y }, side: x > 0 ? "right" : "left" };
};

// The room a label placed at `placement` has inside a window of `size` whose hexagram's centre is at
// `centre` (CSS px), keeping `pad` from the window's edges: how wide it may grow, and how tall. A
// label that grows sideways is centred on its point's height; one that grows up or down, on its
// point's place along the edge.
export const roomFor = (placement: Placement, centre: Point, size: Size, pad = WINDOW_PAD): Size => {
    const x = centre.x + placement.at.x, y = centre.y + placement.at.y;
    const across = (middle: number, length: number) => Math.max(0, 2 * Math.min(middle, length - middle) - 2 * pad);
    switch (placement.side) {
        case "right": return { width: Math.max(0, size.width - x - pad), height: across(y, size.height) };
        case "left": return { width: Math.max(0, x - pad), height: across(y, size.height) };
        case "bottom": return { width: across(x, size.width), height: Math.max(0, size.height - y - pad) };
        case "top": return { width: across(x, size.width), height: Math.max(0, y - pad) };
    }
};

// The hull of `points` (Andrew's monotone chain), anticlockwise in screen coordinates.
export const hull = (points: readonly Point[]): Point[] => {
    const sorted = [...points].sort((a, b) => a.x - b.x || a.y - b.y);
    if (sorted.length < 3) return sorted;
    const cross = (o: Point, a: Point, b: Point) => (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    const half = (list: Point[]) => list.reduce<Point[]>((chain, point) => {
        while (chain.length >= 2 && cross(chain[chain.length - 2], chain[chain.length - 1], point) <= 0) chain.pop();
        chain.push(point);
        return chain;
    }, []);
    const lower = half(sorted), upper = half([...sorted].reverse());
    return [...lower.slice(0, -1), ...upper.slice(0, -1)];
};

// Whether `point` lies inside the convex polygon `polygon` (its edge included), whichever way round
// its corners go.
export const insideConvex = (point: Point, polygon: readonly Point[]): boolean => {
    if (polygon.length < 3) return false;
    let sign = 0;
    for (let index = 0; index < polygon.length; index++) {
        const a = polygon[index], b = polygon[(index + 1) % polygon.length];
        const side = (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x);
        if (side === 0) continue;
        if (sign === 0) sign = Math.sign(side);
        else if (Math.sign(side) !== sign) return false;
    }
    return true;
};

// The way from the middle to the open common settings (#1500): the hull of where the pointer last
// was on the hexagon in the middle and the card's box (window CSS px). Headed for the card, the
// pointer crosses the triangle that faces the screen and stays inside it; resting there a moment
// on the way must not take the dock from the card. Turned aside to a triangle beside it, the
// pointer leaves it at once.
export const corridor = (from: Point, card: { left: number; top: number; right: number; bottom: number }): Point[] =>
    hull([from, { x: card.left, y: card.top }, { x: card.right, y: card.top }, { x: card.right, y: card.bottom }, { x: card.left, y: card.bottom }]);
