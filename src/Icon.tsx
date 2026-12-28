import type { SVGProps } from "react";
export type IconName = "search" | "compass" | "play" | "cube" | "sprout" | "packs" | "activity" | "settings" | "plus" | "arrow" | "check" | "more" | "folder" | "close" | "download";
const paths: Record<IconName, string[]> = {
 search: ["M16 16l5 5","M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0"],
 compass: ["M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0","M16 8 14 14 8 16 10 10Z"],
 play: ["M6 4v16l14-8Z"],
 cube: ["M12 2 22 7.5v10L12 23 2 17.5v-10Z","M2 7.5 12 13l10-5.5M12 13v10M7 5l10 5.5"],
 sprout: ["M12 21v-5C12 8 16 4 22 4c0 7-3 11-10 11M12 17C6 17 2 14 2 8c6 0 10 3 10 9M6 21h12"],
 packs: ["M3 7h18v14H3z", "M7 3h10v4", "M9 12h6"],
 activity: ["M3 12h4l3-7 4 14 3-7h4"],
 settings: ["M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8", "M9 3h6l1 3 3 1 2 5-2 5-3 1-1 3H9l-1-3-3-1-2-5 2-5 3-1z"],
 plus: ["M12 5v14", "M5 12h14"], arrow: ["M15 5l-7 7 7 7"],
 check: ["M5 12l4 4L19 6"], more: ["M5 12h.01", "M12 12h.01", "M19 12h.01"],
 folder: ["M3 7V4h6l2 3h10v13H3z"], close: ["M6 6l12 12", "M18 6L6 18"],
 download: ["M12 3v12", "M7 10l5 5 5-5", "M4 17v4h16v-4"]
};
export function Icon({ name, ...props }: SVGProps<SVGSVGElement> & { name: IconName }) {
 return <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...props}>
   {paths[name].map((d) => <path key={d} d={d} />)}
 </svg>;
}
