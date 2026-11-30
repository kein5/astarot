import assert from "node:assert/strict";
import { test } from "vitest";
import {
    angleOf, baseRotation, centroid, corridor, dockAt, dockPlacement, EDGES, facesInward, hull, indexAt, innerHexagon, insideConvex, inwardSide,
    keptTurns, LABEL_HEIGHT, nearestTurns, nextBeyond, placeFrom, placesBeyond, PLATE_SCALE, pointAngle, pointTriangle, polygon, roomFor, TURN,
    TURN_ENDS, turnOf,
} from "./hexagram.ts";
import type { Placement } from "./hexagram.ts";

type Point = { x: number; y: number };

const close = (actual: number, expected: number, label: string) => assert.ok(Math.abs(actual - expected) < 0.01, `${label}: ${actual} != ${expected}`);

test("the six points go clockwise from the top", () => {
    assert.deepEqual([0, 1, 2, 3, 4, 5].map(pointAngle), [-90, -30, 30, 90, 150, 210]);
});

test("each point's triangle is equilateral and rests on the inner hexagon", () => {
    const radius = 60;
    for (let index = 0; index < 6; index++) {
        const [tip, left, right] = pointTriangle(radius, index);
        close(Math.hypot(tip.x, tip.y), radius, "tip on the outer circle");
        for (const corner of [left, right]) close(Math.hypot(corner.x, corner.y), radius / Math.sqrt(3), "corner on the hexagon");
        // The two triangles of a hexagram of circumradius R have sides R√3; each point's sides are a third: R/√3.
        const length = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y);
        close(length(tip, left), radius / Math.sqrt(3), "tip to corner");
        close(length(left, right), length(tip, left), "base");
    }
    // The top point is straight up.
    const [top] = pointTriangle(radius, 0);
    assert.deepEqual(top, { x: 0, y: -60 });
});

test("the inner hexagon's corners lie between the points", () => {
    const corners = innerHexagon(60);
    assert.equal(corners.length, 6);
    close(corners[0].x, 60 / Math.sqrt(3) * Math.cos(-Math.PI / 3), "first corner at -60°");
    assert.equal(polygon([{ x: 1, y: 2 }, { x: 3, y: -4 }]), "1,2 3,-4");
});

test("at every edge three whole triangles face the screen, whichever way it has turned", () => {
    for (const edge of EDGES) {
        for (let turns = -7; turns <= 7; turns++) {
            const rotation = baseRotation(edge) + TURN * turns;
            const shown = [0, 1, 2, 3, 4, 5].filter(index => facesInward(angleOf(index, rotation), edge));
            assert.equal(shown.length, 3, `${edge}, ${turns} turns`);
        }
    }
});

// #1502, decision 7: unturned, mic input, translation and text to speech face the screen at every
// edge, translation straight in. Before, the right edge showed the voice changer, listening and
// chat reading first.
test("unturned, the first three switches face the screen at every edge, the second straight in", () => {
    for (const edge of EDGES) {
        const rotation = baseRotation(edge);
        assert.deepEqual([0, 1, 2, 3, 4, 5].filter(index => facesInward(angleOf(index, rotation), edge)), [0, 1, 2], edge);
        assert.equal(placeFrom(1, rotation, edge), 0, `${edge}: translation faces straight in`);
    }
    assert.equal(baseRotation("right"), 210);
    assert.equal(baseRotation("left"), 30);
    assert.equal(baseRotation("top"), 120);
    assert.equal(baseRotation("bottom"), 300);
});

// #1502, decision 7: how far it was turned is kept as 0 to 5 points, and the star turns the short
// way to a kept value.
test("the turns are kept as 0 to 5 points and the star turns the short way to them", () => {
    assert.deepEqual([-7, -1, 0, 5, 6, 13].map(keptTurns), [5, 5, 0, 5, 0, 1]);
    assert.equal(nearestTurns(0, 3), 3);
    assert.equal(nearestTurns(0, 4), -2, "two back, not four on");
    assert.equal(nearestTurns(7, 1), 7, "the same place");
    assert.equal(nearestTurns(-5, 0), -6);
});

// #1502, decision 8: an end of the ring turns the hexagram a point towards the switches turned away
// on its side.
test("a press on an end of the ring brings the switch turned away on its side into view", () => {
    for (const edge of EDGES) {
        for (let turns = -3; turns <= 3; turns++) {
            const rotation = baseRotation(edge) + TURN * turns;
            for (const end of TURN_ENDS) {
                const next = indexAt(nextBeyond(end), rotation, edge);
                assert.ok(!facesInward(angleOf(next, rotation), edge), "turned away before");
                assert.ok(facesInward(angleOf(next, rotation + TURN * turnOf(end)), edge), `${edge} ${turns} ${end}: shows after`);
                assert.ok(placesBeyond(end).includes(nextBeyond(end)));
            }
        }
    }
    // The one opposite is behind both ends.
    assert.deepEqual([...placesBeyond(1), ...placesBeyond(-1)].filter(place => place === 3).length, 2);
});

// The hexagram finds the switch at a place by its index (CompanionHandle's nextOn): every place
// has one point, whichever way it has turned, past a whole circle too.
test("the six points take the six places one each, and the point at a place is found from it", () => {
    for (const edge of EDGES) {
        for (let turns = -13; turns <= 13; turns++) {
            const rotation = baseRotation(edge) + TURN * turns;
            const places = [0, 1, 2, 3, 4, 5].map(index => placeFrom(index, rotation, edge));
            assert.deepEqual([...places].sort(), [0, 1, 2, 3, 4, 5], `${edge}, ${turns} turns`);
            assert.deepEqual([0, 1, 2, 3, 4, 5].map(place => places[indexAt(place, rotation, edge)]), [0, 1, 2, 3, 4, 5], `${edge}, ${turns} turns`);
        }
    }
    // Unturned, translation faces straight in, with the voice changer (place 2) and chat reading
    // (place 4) turned away beyond the ends; a turn on, mic input faces straight in.
    assert.deepEqual([0, 2, 4].map(place => indexAt(place, baseRotation("right"), "right")), [1, 3, 5]);
    assert.deepEqual([0, 2, 4].map(place => indexAt(place, baseRotation("right") + TURN, "right")), [0, 2, 4]);
});

test("one turn brings one more feature into view and puts one away", () => {
    const before = [0, 1, 2, 3, 4, 5].filter(index => facesInward(angleOf(index, 30), "right"));
    const after = [0, 1, 2, 3, 4, 5].filter(index => facesInward(angleOf(index, 30 + TURN), "right"));
    assert.equal(before.filter(index => !after.includes(index)).length, 1);
    assert.equal(after.filter(index => !before.includes(index)).length, 1);
});

test("a feature docks out beyond its point, its label growing towards the middle of the screen", () => {
    assert.deepEqual(inwardSide("right"), "left");
    assert.deepEqual(inwardSide("left"), "right");
    assert.deepEqual(inwardSide("top"), "bottom");
    assert.deepEqual(inwardSide("bottom"), "top");
    const { at, side } = dockAt(72, 180, inwardSide("right"));
    assert.deepEqual(at, { x: -72, y: 0 });
    assert.equal(side, "left");
});

// #536: a feature's icon sits in the middle of its triangle, on the line from the centre to its tip.
test("a triangle's middle is on the way to its tip, two thirds of the way out of the hexagon", () => {
    const radius = 58;
    for (let index = 0; index < 6; index++) {
        const triangle = pointTriangle(radius, index);
        const middle = centroid(triangle);
        const angle = (pointAngle(index) * Math.PI) / 180;
        const distance = Math.hypot(middle.x, middle.y);
        assert.ok(Math.abs(Math.atan2(middle.y, middle.x) - Math.atan2(Math.sin(angle), Math.cos(angle))) < 1e-3, `${index}`);
        // The tip at R and the two corners at R/√3, 30° to either side: (R + 2·R/√3·cos 30°) / 3 = 2R/3.
        assert.ok(Math.abs(distance - (2 * radius) / 3) < 1e-2, `${index}: ${distance}`);
    }
});

// #1500: a docked label of any width, one or two lines tall, lies off the plate wherever it docks.
// At a top or bottom edge the two points beside the one facing the screen docked their labels
// back over the plate.
test("a docked label keeps off the plate at every edge, whichever way the hexagram has turned", () => {
    const radius = 58, plate = radius * PLATE_SCALE;
    const box = ({ at, side }: Placement, width: number, height: number) => {
        const x = side === "right" ? [at.x, at.x + width] : side === "left" ? [at.x - width, at.x] : [at.x - width / 2, at.x + width / 2];
        const y = side === "bottom" ? [at.y, at.y + height] : side === "top" ? [at.y - height, at.y] : [at.y - height / 2, at.y + height / 2];
        return { x, y };
    };
    // The nearest point of a box to the centre.
    const reach = ({ x, y }: { x: number[]; y: number[] }) => Math.hypot(Math.max(x[0], 0, -x[1]), Math.max(y[0], 0, -y[1]));
    for (const edge of EDGES) {
        for (let turns = -6; turns <= 6; turns++) {
            const rotation = baseRotation(edge) + TURN * turns;
            for (let index = 0; index < 6; index++) {
                const angle = angleOf(index, rotation);
                if (!facesInward(angle, edge)) continue;
                const placement = dockPlacement(radius + 14, angle, edge, plate + 4);
                for (const width of [40, 160, 320]) {
                    for (const height of [32, LABEL_HEIGHT]) {
                        assert.ok(reach(box(placement, width, height)) >= plate, `${edge}, ${turns} turns, point ${index}, ${width}×${height}`);
                    }
                }
            }
        }
    }
    // The point facing the screen docks as before, towards the middle of the screen.
    assert.deepEqual(dockPlacement(72, 90, "top", 75), dockAt(72, 90, "bottom"));
    // The two beside it at a top edge grow sideways, away from the centre.
    assert.equal(dockPlacement(72, 30, "top", 75).side, "right");
    assert.equal(dockPlacement(72, 150, "top", 75).side, "left");
    // At a side edge every label grows into the screen.
    assert.equal(dockPlacement(72, 120, "right", 75).side, "left");
    assert.equal(dockPlacement(72, 60, "left", 75).side, "right");
});

test("a label is given the room it has inside the window", () => {
    // The right edge: the window is 360 × 240 with the centre on its right side.
    const centre = { x: 360, y: 120 }, size = { width: 360, height: 240 };
    assert.deepEqual(roomFor({ at: { x: -72, y: 0 }, side: "left" }, centre, size, 6), { width: 282, height: 228 });
    assert.deepEqual(roomFor({ at: { x: -66, y: 62 }, side: "left" }, centre, size, 6), { width: 288, height: 104 });
    // The top edge: the window is 580 × 290 with the centre on its top side.
    const top = { x: 290, y: 0 }, along = { width: 580, height: 290 };
    assert.deepEqual(roomFor({ at: { x: 74, y: 36 }, side: "right" }, top, along, 6), { width: 210, height: 60 });
    assert.deepEqual(roomFor({ at: { x: 0, y: 81 }, side: "bottom" }, top, along, 6), { width: 568, height: 203 });
    // Nothing is less than none.
    assert.deepEqual(roomFor({ at: { x: 400, y: 0 }, side: "right" }, top, along, 6), { width: 0, height: 0 });
    // The bottom edge: the window is 580 × 290 with the centre on its bottom side; the label grows up.
    const bottom = { x: 290, y: 290 };
    assert.deepEqual(roomFor({ at: { x: 0, y: -81 }, side: "top" }, bottom, along, 6), { width: 568, height: 203 });
    assert.deepEqual(roomFor({ at: { x: 0, y: -288 }, side: "top" }, bottom, along, 6), { width: 568, height: 0 });
});

test("the hull of points holds them all, and only what lies between them", () => {
    const square = hull([{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 5, y: 5 }, { x: 10, y: 10 }, { x: 0, y: 10 }]);
    assert.equal(square.length, 4, "the point inside is no corner");
    assert.ok(insideConvex({ x: 5, y: 5 }, square));
    assert.ok(insideConvex({ x: 0, y: 5 }, square), "the edge counts");
    assert.ok(!insideConvex({ x: 11, y: 5 }, square));
    assert.ok(insideConvex({ x: 5, y: 5 }, [...square].reverse()), "either way round");
    assert.ok(!insideConvex({ x: 1, y: 1 }, [{ x: 0, y: 0 }, { x: 1, y: 1 }]), "two points hold nothing");
    // Fewer than three points are their own hull, from left to right.
    assert.deepEqual(hull([{ x: 5, y: 0 }, { x: 0, y: 3 }]), [{ x: 0, y: 3 }, { x: 5, y: 0 }]);
    assert.deepEqual(hull([{ x: 1, y: 1 }]), [{ x: 1, y: 1 }]);
    assert.deepEqual(hull([]), []);
});

// #1500: on the way from the middle to the common settings the pointer crosses the triangle that
// faces the screen; turned aside to a triangle beside it, it leaves the way.
test("the way to the common settings covers where the pointer heads for the card, not where it turns aside", () => {
    // The top edge, its centre at (290, 0); the card hangs below, 81 px down. The pointer was last
    // on the hexagon just above its lower side.
    const way = corridor({ x: 290, y: 25 }, { left: 180, top: 81, right: 400, bottom: 277 });
    // Down into the point facing the screen (rvc at the top edge, unturned): on the way.
    const middle = centroid(pointTriangle(58, 3));
    assert.ok(insideConvex({ x: 290 + middle.x, y: middle.y }, way));
    assert.ok(insideConvex({ x: 300, y: 60 }, way));
    // Across into the triangle beside it: off the way.
    assert.ok(!insideConvex({ x: 325, y: 30 }, way));
    assert.ok(!insideConvex({ x: 255, y: 30 }, way));
});
