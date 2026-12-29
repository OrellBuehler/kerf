<script lang="ts">
	// The Proxy queue panel (dock id `proxyQueue`): the preview proxies being built and waiting, in the order they run, each
	// with when it should be done, and the way to steer them — build one next, cancel one, pause the lot, cancel all, and
	// rebuild one that failed. It exists because, with Proxy only on, the preview waits for a proxy and said only that it
	// waited: how long, behind what, and which one mattered were out of sight.
	//
	// What it shows is `proxyQueue` (`proxy-queue.svelte.ts`), read while this panel is on screen and not otherwise; every
	// word and number is `proxy-queue.ts` (pure, bun-tested). A queue of hundreds draws a window of it (`ROW_CAP`, "Show
	// more"): the rows are keyed by asset, so a job that moves keeps its element (focus does not survive the move, and is put
	// back after a key press).
	import { tick } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import Btn from './Btn.svelte';
	import SectionHead from './SectionHead.svelte';
	import EmptyState from './EmptyState.svelte';
	import Icon from './Icon.svelte';
	import IconBtn from './IconBtn.svelte';
	import ProgressBar from './ProgressBar.svelte';
	import { confirmAction } from '#lib/api';
	import { cancelProxyQueueCopy } from '#lib/confirm-copy';
	import { report } from '#lib/ops';
	import { ROW_CAP, failedRows, pipelineHint, pipelineLine, queueRows, summarize } from '#lib/proxy-queue';
	import { proxyQueue } from '#lib/proxy-queue.svelte';
	import { intersectionObserverFor } from '#lib/realm';
	import { tip } from '#lib/tip';
	import { windows } from '#lib/windows.svelte';

	let root = $state<HTMLDivElement | null>(null);

	// Read the queue only while this panel is on screen: a tab behind another, or a hidden window, asks for nothing.
	let visible = $state(true);
	$effect(() => {
		if (!root) return;
		void windows.version;
		const io = intersectionObserverFor(root, (entries) => (visible = entries.at(-1)?.isIntersecting ?? true));
		io.observe(root);
		return () => io.disconnect();
	});
	$effect(() => {
		if (!visible) return;
		return proxyQueue.watch();
	});

	const queue = $derived(proxyQueue.queue);
	const readAt = $derived(new Date(proxyQueue.readAt));
	const summary = $derived(summarize(queue, readAt));
	let cap = $state(ROW_CAP);
	const list = $derived(queueRows(queue, readAt, cap));
	const failed = $derived(failedRows(queue));
	const jobs = $derived(queue?.jobs.length ?? 0);

	/** A pointer click does not leave focus on the button: a focused button swallows Space, and the transport's key would
	 *  stop until something else was clicked. Enter and Space on it (`detail` 0) keep it. */
	function release(e: MouseEvent) {
		if (e.detail > 0) (e.currentTarget as HTMLElement | null)?.blur();
	}

	/** Run a call about the queue; what the backend refuses is said as a notice. */
	async function run(op: () => Promise<void>) {
		try {
			await op();
		} catch (e) {
			report(e);
		}
	}

	/** Where focus goes when the row it was on has gone: the row now in its place, else the one before it, else the
	 *  panel itself — not to the page, where the next key would be a shortcut. */
	async function refocus(index: number) {
		await tick();
		const rows = root?.querySelectorAll<HTMLElement>('[data-row]') ?? [];
		const next = rows[Math.min(index, rows.length - 1)];
		(next?.querySelector<HTMLElement>('button') ?? root)?.focus();
	}

	/** A row that moved lost focus with its place in the document: put it back on the job (its Cancel, now that Build next
	 *  is not offered to the first one waiting). */
	async function refocusJob(id: string) {
		await tick();
		const row = root?.querySelector<HTMLElement>(`[data-row][data-asset="${CSS.escape(id)}"]`);
		(row?.querySelector<HTMLElement>('button') ?? root)?.focus();
	}

	function build(e: MouseEvent, id: string) {
		const keyboard = e.detail === 0;
		release(e);
		void run(() => proxyQueue.prioritize(id)).then(() => (keyboard ? refocusJob(id) : undefined));
	}

	function cancel(e: MouseEvent, id: string, index: number) {
		const keyboard = e.detail === 0;
		release(e);
		void run(() => proxyQueue.cancel(id)).then(() => (keyboard ? refocus(index) : undefined));
	}

	function rebuild(e: MouseEvent, id: string) {
		release(e);
		void run(() => proxyQueue.rebuild(id));
	}

	function pause(e: MouseEvent) {
		const keyboard = e.detail === 0;
		release(e);
		void run(() => proxyQueue.setPaused(!queue?.paused)).then(async () => {
			// Resuming a queue with nothing in it takes the buttons away, and the focus with them: keep it in the panel.
			if (!keyboard) return;
			await tick();
			if (!root?.querySelector('[data-testid="proxy-queue-pause"]')) root?.focus();
		});
	}

	async function cancelAll(e: MouseEvent) {
		const keyboard = e.detail === 0;
		release(e);
		if (jobs === 0) return;
		const copy = cancelProxyQueueCopy(jobs);
		if (!(await confirmAction(copy.message, copy.title, copy))) return;
		await run(() => proxyQueue.cancelAll());
		// With nothing left to cancel the button goes, and the focus with it: keep it in the panel.
		if (keyboard) {
			await tick();
			root?.focus();
		}
	}
</script>

<div class="pq" bind:this={root} tabindex="-1" data-testid="proxy-queue">
	<!-- Three short lines at most, so a short panel keeps its height for the list: the count and where the proxies are encoded
	     with Pause and Cancel all beside them, the time across the width, and the line that says why nothing moves. -->
	<header class="head">
		<div class="count">
			<span class="n" data-testid="proxy-queue-count">{summary.count}</span>
			{#if queue && jobs > 0}<span class="pipeline" data-testid="proxy-queue-pipeline" {@attach fromAction(tip, () => pipelineHint(queue.pipeline))}>· {pipelineLine(queue.pipeline)}</span>{/if}
		</div>
		{#if summary.time}<div class="time" data-testid="proxy-queue-time">{summary.time}</div>{/if}
		<!-- Nothing queued and nothing paused, there is nothing to steer: the buttons go rather than sit greyed out (paused and
		     empty, Resume stays and Cancel all, with nothing to cancel, goes). -->
		{#if queue && (jobs > 0 || queue.paused)}
			<div class="actions">
				<Btn
					size="sm"
					icon={queue.paused ? 'play' : 'pause'}
					iconSize={13}
					pending={proxyQueue.working}
					title={queue.paused ? 'Start building the proxies again' : 'Let the build under way finish and start nothing new'}
					data-testid="proxy-queue-pause"
					onclick={pause}>{queue.paused ? 'Resume' : 'Pause'}</Btn
				>
				{#if jobs > 0}
					<Btn
						size="sm"
						variant="destructive"
						data-quiet
						icon="x"
						iconSize={13}
						pending={proxyQueue.working}
						title="Stop building and forget every proxy in the queue"
						data-testid="proxy-queue-cancel-all"
						onclick={cancelAll}>Cancel all</Btn
					>
				{/if}
			</div>
		{/if}
		<div class="status" role="status">
			{#if summary.note}
				<Icon n={summary.tone === 'waiting' ? 'clock' : 'pause'} s={12} />
				<span data-testid="proxy-queue-note">{summary.note}</span>
			{/if}
		</div>
	</header>

	{#if proxyQueue.error}
		<p class="error" role="alert">
			<Icon n="alert-triangle" s={13} color="var(--danger)" />
			<span>Couldn't read the proxy queue — {proxyQueue.error}</span>
			<Btn size="sm" variant="ghost" onclick={(e: MouseEvent) => (release(e), void proxyQueue.refresh())}>Try again</Btn>
		</p>
	{/if}

	<div class="body">
		{#if queue && jobs === 0}
			<EmptyState
				icon="package-check"
				title="Nothing to wait for"
				hint="The preview proxies of new footage are queued here as it is imported, and as you rebuild or ask for one."
				pad={failed.length > 0 ? 16 : 36}
			/>
		{/if}

		{#if list.rows.length > 0}
			<ol class="rows" role="list" aria-label="Preview proxies, in the order they are built">
				{#each list.rows as row, i (row.id)}
					<li class="row" data-row data-state={row.state} data-testid="proxy-row" data-asset={row.id}>
						<span class="pos" aria-hidden="true">{row.position}</span>
						<div class="main">
							<div class="name" {@attach fromAction(tip, () => row.name)}>{row.name}</div>
							<div class="line">
								<span class="meta">{row.meta}</span>
								{#if row.eta}<span class="eta" {@attach fromAction(tip, () => row.etaTitle)} data-testid="proxy-row-eta">{row.eta}</span>{/if}
							</div>
							{#if row.state === 'building'}
								<ProgressBar value={row.fraction} label="Building the proxy of {row.name}" height={4} />
								<div class="progress" data-testid="proxy-row-progress">{row.progress}</div>
							{/if}
						</div>
						<div class="acts">
							{#if row.canPrioritize}
								<!-- Says what it does where the row has room for it; a narrow panel keeps the glyph and its tooltip. -->
								<Btn
									size="sm"
									variant="ghost"
									class="next"
									icon="arrow-up-to-line"
									iconSize={13}
									title={{ text: 'Build next', detail: 'Moves it to the front of the proxies that are waiting.' }}
									aria-label="Build next: the proxy of {row.name}"
									pending={proxyQueue.busy.has(row.id)}
									data-testid="proxy-row-next"
									onclick={(e: MouseEvent) => build(e, row.id)}><span class="next-label">Build next</span></Btn
								>
							{/if}
							<IconBtn
								size={24}
								title={row.state === 'building' ? 'Cancel this build' : 'Cancel this proxy'}
								aria-label="Cancel the proxy of {row.name}"
								pending={proxyQueue.busy.has(row.id)}
								data-testid="proxy-row-cancel"
								onclick={(e: MouseEvent) => cancel(e, row.id, i)}><Icon n="x" s={13} /></IconBtn
							>
						</div>
					</li>
				{/each}
			</ol>
			{#if list.more > 0}
				<div class="more" data-testid="proxy-queue-more">
					<span>and {list.more} more</span>
					<Btn size="sm" variant="ghost" onclick={(e: MouseEvent) => (release(e), (cap += ROW_CAP))}
						>Show {Math.min(list.more, ROW_CAP)} more</Btn
					>
				</div>
			{/if}
		{/if}

		{#if failed.length > 0}
			<SectionHead label="Failed ({failed.length})" level={3} />
			<ul class="rows" role="list" aria-label="Preview proxies that failed">
				{#each failed as f (f.id)}
					<li class="row failed" data-testid="proxy-failed" data-asset={f.id}>
						<span class="pos" aria-hidden="true"><Icon n="alert-triangle" s={13} color="var(--danger)" /></span>
						<div class="main">
							<div class="name" {@attach fromAction(tip, () => f.name)}>{f.name}</div>
							<div class="reason" data-selectable>{f.reason}</div>
						</div>
						<div class="acts">
							<Btn
								size="sm"
								icon="refresh-cw"
								iconSize={12}
								aria-label="Rebuild the proxy of {f.name}"
								pending={proxyQueue.busy.has(f.id)}
								data-testid="proxy-failed-rebuild"
								onclick={(e: MouseEvent) => rebuild(e, f.id)}>Rebuild</Btn
							>
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</div>

<style>
	.pq {
		flex: 1;
		min-height: 0;
		min-width: 0;
		display: flex;
		flex-direction: column;
		box-sizing: border-box;
		background: var(--surface-panel);
		outline: none;
		container-type: inline-size;
		container-name: pq;
	}
	.head {
		flex: none;
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: 3px 10px;
		padding: 8px var(--panel-pad);
		border-bottom: var(--line-width) solid var(--border-subtle);
	}
	.count {
		grid-column: 1;
		grid-row: 1;
		display: flex;
		align-items: baseline;
		gap: 5px;
		min-width: 0;
		white-space: nowrap;
	}
	/* Wraps rather than run under the buttons ("No proxies queued" beside Resume in a narrow panel). */
	.n {
		flex: 0 1 auto;
		min-width: 0;
		white-space: normal;
		font: var(--type-ui);
		font-weight: 600;
		color: var(--text-primary);
	}
	.time {
		grid-column: 1 / -1;
		grid-row: 2;
		font-size: var(--text-xs);
		color: var(--text-secondary);
		font-variant-numeric: tabular-nums;
	}
	.pipeline {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		font-size: var(--text-xs);
		color: var(--text-muted);
	}
	.actions {
		grid-column: 2;
		grid-row: 1;
		display: flex;
		gap: 6px;
	}
	/* Too narrow to say where they are built beside the buttons: that goes, rather than end in an ellipsis. */
	@container pq (max-width: 339.98px) {
		.pipeline {
			display: none;
		}
	}
	.status {
		grid-column: 1 / -1;
		display: flex;
		align-items: flex-start;
		gap: 6px;
		min-height: 0;
		font-size: var(--text-xs);
		line-height: 1.4;
		color: var(--text-secondary);
	}
	.status:empty {
		display: none;
	}
	.status :global(svg) {
		margin-top: 2px;
		color: var(--warning);
	}
	.error {
		flex: none;
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 6px;
		margin: 0;
		padding: 8px var(--panel-pad);
		font-size: var(--text-xs);
		color: var(--text-primary);
		background: var(--danger-surface);
	}
	.body {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 8px var(--panel-pad) 12px;
	}
	.rows {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.row {
		display: grid;
		grid-template-columns: 22px minmax(0, 1fr) auto;
		align-items: start;
		gap: 8px;
		padding: 7px 6px 7px 8px;
		border-radius: var(--radius-sm);
		background: var(--surface-raised);
		border: var(--line-width) solid var(--border-subtle);
	}
	/* Kerf's own work is amber; the agent's is cyan. */
	.row[data-state='building'] {
		border-color: color-mix(in srgb, var(--kerf-500) 40%, transparent);
	}
	.row.failed {
		border-color: color-mix(in srgb, var(--danger) 40%, transparent);
	}
	.pos {
		padding-top: 1px;
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
		color: var(--text-muted);
		text-align: right;
	}
	.main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 3px;
	}
	.name {
		font-size: var(--text-sm);
		font-weight: 500;
		color: var(--text-primary);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: 0 8px;
		font-size: var(--text-xs);
		color: var(--text-muted);
		font-variant-numeric: tabular-nums;
	}
	.eta {
		margin-left: auto;
		color: var(--text-secondary);
		white-space: nowrap;
	}
	.progress {
		font-size: var(--text-xs);
		color: var(--text-secondary);
		font-variant-numeric: tabular-nums;
	}
	.reason {
		font-size: var(--text-xs);
		line-height: 1.4;
		color: var(--text-secondary);
		overflow-wrap: anywhere;
		display: -webkit-box;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	/* Room for both buttons whether the row has one or two, so the times above them line up down the list: Build next with
	   its words and Cancel where the panel has room for them, the two glyphs where it has not. */
	.acts {
		box-sizing: border-box;
		/* Build next in the widest theme typeface (System UI, 96.5 px in the harness) + 2 + Cancel's 24, and a little to spare. */
		width: 126px;
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 2px;
	}
	.failed .acts {
		width: auto;
	}
	/* Neither button gives way to the other: Cancel keeps its 24 px target beside the widest typeface's Build next. */
	.acts > :global(*) {
		flex: none;
	}
	.acts :global(.k-btn.next) {
		padding: 0 7px;
	}
	@container pq (max-width: 359.98px) {
		.acts {
			width: 52px;
		}
		.next-label {
			display: none;
		}
		.acts :global(.k-btn.next) {
			width: 24px;
			height: 24px;
			padding: 0;
		}
	}
	.more {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 6px 4px 0;
		font-size: var(--text-xs);
		color: var(--text-muted);
	}
</style>
