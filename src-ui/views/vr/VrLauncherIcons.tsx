import type { SVGProps } from "react";

// Marks the launcher draws itself, as the app's image set has none for them (#1314, V-4).

// More windows: four tiles.
export const WindowsSvg = (props: SVGProps<SVGSVGElement>) => (
    <svg viewBox="0 0 24 24" {...props}>
        <rect x="3" y="3" width="8" height="8" rx="1.5" />
        <rect x="13" y="3" width="8" height="8" rx="1.5" />
        <rect x="3" y="13" width="8" height="8" rx="1.5" />
        <rect x="13" y="13" width="8" height="8" rx="1.5" />
    </svg>
);

// Routes (#1077): three lines from the left, each ending in a point on the right.
export const RoutesSvg = (props: SVGProps<SVGSVGElement>) => (
    <svg viewBox="0 0 24 24" {...props}>
        <circle cx="4.5" cy="12" r="2.5" />
        <path d="M6.5 11h4.2l3.1-5H18v2h-3.1l-2.5 4 2.5 4H18v2h-4.2l-3.1-5H6.5z" />
        <circle cx="19.5" cy="7" r="2.5" />
        <circle cx="19.5" cy="17" r="2.5" />
        <rect x="11" y="11" width="7" height="2" />
        <circle cx="19.5" cy="12" r="2.5" />
    </svg>
);

// Stop: a square, as a player's stop.
export const StopSvg = (props: SVGProps<SVGSVGElement>) => (
    <svg viewBox="0 0 24 24" {...props}>
        <rect x="5" y="5" width="14" height="14" rx="2.5" />
    </svg>
);

// What the app uses of the PC (#1924): three bars of a meter, rising.
export const ResourcesSvg = (props: SVGProps<SVGSVGElement>) => (
    <svg viewBox="0 0 24 24" {...props}>
        <rect x="3" y="13" width="4.5" height="8" rx="1" />
        <rect x="9.75" y="8" width="4.5" height="13" rx="1" />
        <rect x="16.5" y="3" width="4.5" height="18" rx="1" />
    </svg>
);
