// The CPU limit's arithmetic, mirrored from kerf-core's `engine/cpu.rs` so Settings › Performance can say what a share buys
// while it is being dragged (the backend says it again once the write lands): `threadsFor` is `threads_for`, and
// `cpu-budget.test.ts` replays its unit tests. Change one with the other.

/** `MIN_CPU_PERCENT`: the least share the engine allows (the backend also reports it, `cpu_min_percent`). */
export const MIN_CPU_PERCENT = 10;
/** The steps the slider and the three presets move in. */
export const CPU_STEP = 5;

/** `clamp_percent`. */
export const clampPercent = (percent: number, min = MIN_CPU_PERCENT): number => Math.min(100, Math.max(min, percent));

/** Cores to threads at `percent` (`threads_for`): at least one thread and never more than the machine has, so 10 % of a
 *  4-core laptop is 1 rather than 0. */
export function threadsFor(cores: number, percent: number, min = MIN_CPU_PERCENT): number {
	const c = Math.max(1, Math.trunc(cores));
	return Math.min(c, Math.max(1, Math.round((c * clampPercent(percent, min)) / 100)));
}

/** A share as the row writes it, typed or dragged: on the 5 % steps, within the engine's range (33 is written as 35). */
export const snapPercent = (percent: number, min = MIN_CPU_PERCENT): number => clampPercent(Math.round(percent / CPU_STEP) * CPU_STEP, min);
