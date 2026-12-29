<script lang="ts">
	import { untrack } from 'svelte';
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import Badge from './Badge.svelte';
	import Btn from './Btn.svelte';
	import SectionHead from './SectionHead.svelte';
	import IconBtn from './IconBtn.svelte';
	import McpConnect from './McpConnect.svelte';
	import AgentChat from './AgentChat.svelte';
	import AgentChatComposer from './AgentChatComposer.svelte';
	import ChoiceChips from './ChoiceChips.svelte';
	import ProposalActions from './ProposalActions.svelte';
	import { toast } from '#lib/notifications.svelte';
	import { ui } from '#lib/editor-ui.svelte';
	import { editor } from '#lib/state.svelte';
	import { agent } from '#lib/agent.svelte';
	import { chat, type AgentMode } from '#lib/agent-chat.svelte';
	import { assistantChipLegend, chatLine } from '#lib/agent-chat';
	import { workWithHint } from '#lib/agent-provider';
	import { settings } from '#lib/settings.svelte';
	import { timeDisplay } from '#lib/time-display.svelte';
	import { dismissTask, readyCard, resolveReady } from '#lib/agent-tasks';
	import { contextMenu } from '#lib/context-menu.svelte';
	import type { MenuItem } from '#lib/context-menu.svelte';
	import { groupEntries, polarity } from '#lib/diff';
	import { confirmReplaceCaptions } from '#lib/title-actions';
	import { QUICK_EDIT_STEPS } from '#lib/analysis-steps';
	import { goForwardToLatest, inspectChange, loadHeadOfHistory, restoreProposal, returnToProposalBase, revertRefusal, undoProposalStep } from '#lib/proposal-actions';
	import { backToAction, undoAction } from '#lib/undo-guard';
	import { headRef } from '#lib/revision-ref';
	import { intersectionObserverFor, windowOf } from '#lib/realm';
	import { entryId } from '#lib/staged-subset';
	import { groupState, pickLine } from '#lib/review-picks';
	import { changeLine, changeWord, headlineParts, reviewWarning } from '#lib/proposal-ui';
	import { QUICK_EDIT_HELD, cutAssets, cutSignature, heldWhilePreviewing, isLocalPreset, quickTarget, silenceOutcome, targetNote } from '#lib/quick-edits';
	import { errorMessage, holdForPreview, report } from '#lib/ops';
	import { ROWS_SHOWN, backNote, goLabel, goName, goTip, historyRows, needsOlderForHead, relativeTime, undoneBranch, wentTo, windowRows, type HistoryRow } from '#lib/history-view';
	import { STATUS_MAP, PRESETS } from './data';
	import { agentLine, agentPurpose, connectState, queueEmptyHint, QUEUE_EMPTY_NO_AGENT, queuedChipLegend, reviewOffNote, showComposerHint } from '#lib/agent-status';
	import type { EditSource, Task, TaskStatus, TimelineDiff } from '#lib/types';
	import { tip } from '#lib/tip';

	const working = $derived(agent.working);
	const disabled = $derived(editor.assets.length === 0 || editor.busy);
	/** The footage the one-asset quick edits act on, said beside them (`quick-edits.ts`). */
	const target = $derived(
		quickTarget({
			clipAssetId: editor.selectedClip?.asset_id,
			assetId: editor.selectedAssetId,
			assets: editor.assets,
			timeline: editor.liveTimeline
		})
	);

	let draft = $state('');

	// How to connect an agent: the local MCP endpoint and the setup for each client. The connection itself (who has spoken
	// to the endpoint lately, the token, why it is down) is `agent`'s, shared with the first-run card; the card under the
	// status line is `agent.connectOpen`, so the first-run button can open it.
	let connectEl = $state<HTMLElement | null>(null);
	let quickOpen = $state(true);
	/** The panel's own height: below ~520 px there is no room for the composer's hint line. */
	let panelHeight = $state(0);
	let copied = $state<string | null>(null);
	/** The token is dots on screen until asked for (`McpConnect`); copying always takes the real one. */
	let revealed = $state(false);
	const mcpInfo = $derived(agent.mcp);
	const endpoint = $derived(agent.endpoint);
	const claudeCmd = $derived(mcpInfo?.claude_code_command || `claude mcp add --transport http kerf ${endpoint}`);

	// Polled, because an agent arriving is not an event the app hears.
	$effect(() => agent.watch());

	// Two ways to work: the assistant Kerf runs itself with the provider the settings name (a chat), or an agent that connects
	// over MCP and takes tasks from the queue. Both edit through the same staging, so the proposal card below serves either.
	// The provider's settings can change without the chat asking (Settings › Advanced › Reset all), so they are read again.
	$effect(() => {
		void [settings.agentProvider, settings.agentModel, settings.agentOpenaiModel, settings.agentCustomUrl, settings.agentCustomFormat, settings.agentCustomModel];
		untrack(() => void chat.load());
	});
	const serverError = $derived(agent.serverError);
	const connected = $derived(agent.connected);
	const mode = $derived(chat.modeFor(connected));
	const chatMode = $derived(mode === 'chat');
	/** A Quick edit that is not run here goes to the assistant while the chat shows and can be sent to, else to the queue. */
	const asksAssistant = $derived(chatMode && chat.provider !== null && chat.provider.missing === null);
	const handOff = $derived(asksAssistant ? 'Ask the assistant' : 'Queue for agent');
	const line = $derived(
		chatMode
			? chatLine({ provider: chat.provider, running: chat.running, model: chat.model, status: chat.state.status })
			: agentLine({ serverError, connected, lastSeen: agent.lastSeen, working })
	);
	/** The external agent's line reads in lower case after its text; a model id, a host and a provider's name read as they are. */
	const lineDetail = $derived(chatMode ? line.detail : (line.detail?.toLowerCase() ?? null));
	const link = $derived(connectState({ serverError, connected, lastSeen: agent.lastSeen }));
	const composerHint = $derived(
		connected ? 'Queued tasks run when your agent picks them up.' : 'Queued tasks wait here until you connect an agent.'
	);

	// The setup card is for an agent that is not there yet: once one connects, it folds away on its own (asked for again, it
	// opens again, and stays — the check is of the moment it connects, not of the state).
	let wasConnected = false;
	$effect(() => {
		const now = connected;
		if (now && !wasConnected && untrack(() => agent.connectOpen)) agent.connectOpen = false;
		wasConnected = now;
	});

	async function copy(text: string, key: string) {
		try {
			await navigator.clipboard.writeText(text);
			copied = key;
			setTimeout(() => {
				if (copied === key) copied = null;
			}, 1400);
		} catch {
			toast.error("Couldn't copy — select the text and copy manually");
		}
	}

	// Most actionable first: the agent's current work and anything awaiting review.
	const RANK: Record<TaskStatus, number> = { ready: 0, working: 1, queued: 2, failed: 3, done: 4 };
	const queue = $derived(
		[...agent.tasks].sort((a, b) => RANK[a.status] - RANK[b.status] || a.created_at.localeCompare(b.created_at))
	);

	// ---- the history: who made each edit, and where the cut is among them ------------------------------------------------
	// The edit log of the whole project, the user's and the agent's, in its own section the Edit menu can bring up
	// (`data-history`). Going back moves the head and deletes nothing, but what is after it (*undone*) is kept only until the
	// next edit — and applying a proposal is one. The rows are made once per change of the history; how long ago each was is
	// made from its time as the clock moves, and only while the section is looked at, so the list is not rebuilt every half minute.
	let now = $state(Date.now());
	const allRows = $derived(historyRows(editor.history));
	let shown = $state(ROWS_SHOWN);
	const view = $derived(windowRows(allRows, shown));
	const branch = $derived(undoneBranch(editor.history));
	const agentMade = $derived(editor.history.some((r) => r.source === 'agent'));

	const sourceTint: Record<EditSource, string> = {
		agent: 'var(--agent-300)',
		user: 'var(--kerf-400)',
		system: 'var(--text-muted)'
	};
	const sourceIcon: Record<EditSource, string> = {
		agent: 'plug',
		user: 'hand',
		system: 'history'
	};

	let scroller = $state<HTMLElement | null>(null);
	let historyEl = $state<HTMLElement | null>(null);
	/** The History section has scrolled into the upper part of the panel, or the scroll is at its end (History is last, and
	 *  a short one never reaches the top): its tab is the one that is on. */
	let historyInView = $state(false);
	let atEnd = $state(false);
	const atHistory = $derived(historyInView || atEnd);
	$effect(() => {
		if (!scroller || !historyEl) return;
		// From the panel's own window: a detached panel's element reads as never intersecting through the editor's observer.
		const watch = intersectionObserverFor(scroller, ([e]) => (historyInView = e.isIntersecting), { root: scroller, rootMargin: '0px 0px -55% 0px' });
		watch.observe(historyEl);
		return () => watch.disconnect();
	});
	$effect(() => {
		if (!(historyInView || atEnd) || !scroller) return;
		now = Date.now();
		const win = windowOf(scroller);
		const t = win.setInterval(() => (now = Date.now()), 30_000);
		return () => win.clearInterval(t);
	});
	// A cut stepped back further than the newest page reaches has no current row in the page, and every row would read as undone:
	// older edits are read until the one the cut is at is in.
	let findingHead = false;
	$effect(() => {
		if (findingHead || !needsOlderForHead(editor.history, editor.historyMore)) return;
		findingHead = true;
		void loadHeadOfHistory().finally(() => (findingHead = false));
	});
	function onScroll() {
		const s = scroller;
		atEnd = !!s && s.scrollTop > 0 && s.scrollTop + s.clientHeight >= s.scrollHeight - 2;
	}
	const calm = () => (scroller ? windowOf(scroller) : window).matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
	function showHistory() {
		historyEl?.scrollIntoView({ block: 'start', behavior: calm() ? 'auto' : 'smooth' });
	}
	function showAgent() {
		scroller?.scrollTo({ top: 0, behavior: calm() ? 'auto' : 'smooth' });
	}

	/** Move the cut to a revision. Going back loses nothing by itself (what is after it stays until the next edit), so it asks
	 *  nothing; it says where the cut is now, for how long the rest is kept, and gives an Undo that holds only while the cut is
	 *  still where the move put it. A refusal is reported, not dropped; a revision that is gone is a sentence. */
	async function goTo(row: HistoryRow) {
		const from = headRef(editor.history);
		const later = editor.history.filter((r) => r.seq > row.seq).length;
		try {
			await editor.revertTo(row.seq);
		} catch (e) {
			report(/revision not found/i.test(errorMessage(e)) ? new Error(revertRefusal(e)) : e);
			return;
		}
		const said = wentTo(row.label, row.state, later);
		toast.info(said.text, { ...(said.description ? { description: said.description } : {}), action: backToAction(from), duration: 9000 });
	}

	// ---- the agent's pending proposal ---------------------------------------
	const staged = $derived(editor.staged);
	const headline = $derived(staged ? headlineParts(staged.diff, editor.fps, timeDisplay.mode) : []);
	const groups = $derived(staged ? groupEntries(staged.diff.entries) : []);

	// The ticks are `agent`'s (the bar under the timeline applies what the card has ticked); the effect keeps them to
	// changes the proposal still has and reads the cut the ones that come along are worked out against.
	const picks = $derived(agent.picks);
	const along = $derived(agent.along);
	const pickable = $derived(agent.rows);
	/** At 1366×768 the panel is ~420 px tall and ~250 of it scrolls above the pinned row: the card is one line a change and its
	 *  header two lines, so more than two changes are on screen. (The composer's hint goes at the same height.) */
	const compact = $derived(panelHeight > 0 && !showComposerHint(panelHeight));
	/** What applying would do that the user should know first: the cut changed since the proposal was staged, and/or it is stepped
	 *  back in History so the apply would drop what is after it. */
	const warning = $derived(
		staged ? reviewWarning({ stale: staged.stale, gap: agent.editsSince, partial: picks.size > 0 && !agent.coversAll, undone: branch }) : null
	);
	$effect(() => {
		void editor.staged?.updated_at;
		void agent.picks;
		agent.syncProposal();
	});

	// The setup card is for a panel with nothing in it; once a proposal lands it is the proposal that matters,
	// and at 1280×720 the card pushed it off the screen. (Asked for again, it opens again.)
	let hadStaged = false;
	$effect(() => {
		const has = staged !== null;
		if (has && !hadStaged) agent.connectOpen = false;
		hadStaged = has;
	});

	// The design system already names these three; a proposal is a diff.
	const polarityTint: Record<'added' | 'removed' | 'changed', string> = {
		added: 'var(--diff-add)',
		removed: 'var(--diff-remove)',
		changed: 'var(--diff-shift)'
	};
	const polarityMark: Record<'added' | 'removed' | 'changed', string> = {
		added: '+',
		removed: '−',
		changed: '~'
	};

	// ---- "what did that edit change?" --------------------------------------
	// Same diff engine, pointed at the edit log: a revision label says which
	// operation ran, not what it did to the cut.
	let openRevision = $state<number | null>(null);
	let revisionDiffs = $state<Record<number, TimelineDiff | null>>({});

	async function toggleRevision(seq: number) {
		if (openRevision === seq) {
			openRevision = null;
			return;
		}
		openRevision = seq;
		if (!(seq in revisionDiffs)) {
			try {
				revisionDiffs[seq] = await editor.revisionDiff(seq);
			} catch {
				revisionDiffs[seq] = null;
			}
		}
	}

	function metaFor(t: Task): string | null {
		if (t.result) return t.result;
		if (t.status === 'queued') return 'waiting · an agent claims it over MCP';
		if (t.status === 'working') return 'agent working over MCP';
		return null;
	}

	async function submit() {
		const v = draft.trim();
		if (disabled || !v) return;
		draft = '';
		try {
			await agent.add(v);
			toast.success(connected ? 'Task queued for your agent' : 'Task queued — waiting for an agent');
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		}
	}

	function onInputKey(e: KeyboardEvent) {
		if (e.key === 'Enter' && !e.shiftKey) {
			e.preventDefault();
			void submit();
		}
	}

	/** Leave the done edit in the queue's history. It is added only now, after the edit has run, so a
	 *  connected agent never sees a task it could claim and redo; failing to record it is not worth an error. */
	async function record(preset: string) {
		try {
			const task = await agent.add(preset);
			if (task) await agent.resolve(task.id);
		} catch {
			/* the edit is on the timeline and in the history; the queue entry is a courtesy */
		}
	}

	async function runPreset(p: string) {
		if (!isLocalPreset(p)) {
			if (asksAssistant) {
				if (!(await chat.sendText(p))) toast.error(chat.error ?? 'The assistant could not take that');
				return;
			}
			try {
				await agent.add(p);
				toast.info(connected ? `Queued “${p}” for your agent` : `Queued “${p}” — waiting for an agent`);
			} catch (e) {
				toast.error(e instanceof Error ? e.message : String(e));
			}
			return;
		}
		// Before anything is analyzed or read: the cut on screen is the proposal's, not the project's.
		if (holdForPreview()) return;
		if (editor.assets.length === 0) {
			toast.error('Import media first');
			return;
		}
		// The one preset that writes over something the user may care about: captions
		// from transcripts replace a set already on the cut, an imported one included.
		if (p === 'Caption the cut' && !(await confirmReplaceCaptions())) return;
		try {
			if (p === 'Remove silences') {
				if (!target) throw new Error('Import media first');
				// Only the silent spans are read: not a transcript, not the beat.
				await ui.ensureAnalysis(target.id, QUICK_EDIT_STEPS.silences);
				const before = cutSignature(editor.timeline);
				await editor.removeSilence(target.id);
				const out = silenceOutcome(target, cutSignature(editor.timeline) !== before);
				toast[out.kind](out.text);
				if (out.kind === 'success') await record(p);
			} else if (p === 'Cut to the beat') {
				// The grid comes from the music, so analyze whatever is on the audio tracks.
				const music = cutAssets(editor.timeline, 'audio');
				if (music.length === 0) throw new Error('Put music on an audio track first');
				for (const id of music) await ui.ensureAnalysis(id, QUICK_EDIT_STEPS.beat);
				const before = cutSignature(editor.timeline);
				await editor.snapToBeats();
				// A grid that does not reach the cuts leaves them alone; say so
				// rather than claiming an alignment that never happened.
				if (cutSignature(editor.timeline) === before) toast.info('No cuts were near a beat');
				else {
					toast.success('Aligned the cuts to the beat');
					await record(p);
				}
			} else if (p === 'Caption the cut') {
				// Captions read from the clips' transcripts, so analyze whatever is
				// in the cut but has not been transcribed yet.
				const sources = cutAssets(editor.timeline);
				if (sources.length === 0) throw new Error('Put a clip on the timeline first');
				for (const id of sources) await ui.ensureAnalysis(id, QUICK_EDIT_STEPS.captions);
				await editor.generateCaptions();
				const n = (editor.timeline.overlays ?? []).filter((o) => o.generated).length;
				toast.success(`Captioned the cut — ${n} line${n === 1 ? '' : 's'}`, { action: undoAction() });
				await record(p);
			} else if (p === 'Frame for the delivery') {
				// Smart crop only matters once the project has a frame to be cut
				// for; without one the frame follows the footage and every shot
				// already fills it.
				await editor.smartCrop();
				toast.success('Framed every shot for the project frame', { action: undoAction() });
				await record(p);
			}
		} catch (e) {
			report(e);
		}
	}

	function iconColor(status: TaskStatus): string {
		if (status === 'working' || status === 'ready') return 'var(--agent-300)';
		if (status === 'done') return 'var(--green-400)';
		if (status === 'failed') return 'var(--red-400)';
		return 'var(--text-muted)';
	}

	/** The status line's button: open the setup card under it, or fold it away again. */
	function toggleConnect() {
		agent.connectOpen = !agent.connectOpen;
		if (agent.connectOpen) queueMicrotask(() => connectEl?.scrollIntoView({ block: 'nearest' }));
	}

	/** Open the setup card, from wherever the panel says there is no agent yet, and bring it into view. */
	function openConnect() {
		agent.connectOpen = true;
		queueMicrotask(() => connectEl?.scrollIntoView({ block: 'nearest' }));
	}

	// Right-click on the panel (outside text fields): copy the connection details
	// and quick-queue a preset task.
	function onAgentContextMenu(e: MouseEvent) {
		const t = e.target as Element | null;
		if (t?.closest('input, textarea, [contenteditable="true"], [data-selectable]')) return;
		const items: MenuItem[] = [
			{ label: 'Copy MCP endpoint', icon: 'copy', action: () => void copy(endpoint, 'endpoint') },
			{ label: 'Copy connect command', icon: 'copy', action: () => void copy(claudeCmd, 'cmd') },
			{ type: 'separator' },
			...PRESETS.map((p): MenuItem => {
				const held = heldWhilePreviewing(p, editor.previewingStaged);
				return {
					label: `${isLocalPreset(p) ? 'Run now' : handOff}: ${p}`,
					icon: 'list-plus',
					disabled: disabled || held,
					reason: held ? QUICK_EDIT_HELD : undefined,
					action: () => void runPreset(p)
				};
			})
		];
		contextMenu.show(e, items);
	}
</script>

{#snippet secHead(label: string, right: string | null, id?: string)}
	<SectionHead {label} {id}>
		{#if right}<span style="font-size:var(--text-sm);color:var(--text-muted)">{right}</span>{/if}
	</SectionHead>
{/snippet}

{#snippet copyRow(value: string, key: string)}
	<div
		style="display:flex;align-items:flex-start;gap:6px;background:var(--surface-inset);border:var(--line-width) solid var(--border-subtle);border-radius:var(--radius-sm);padding:6px 6px 6px 9px"
	>
		<code
			data-selectable
			style="flex:1;min-width:0;padding-top:4px;font-family:var(--font-mono);font-size:var(--text-sm);line-height:1.45;color:var(--text-secondary);white-space:pre-wrap;overflow-wrap:anywhere"
			>{value}</code
		>
		<IconBtn
			title={copied === key ? 'Copied' : 'Copy to clipboard'}
			size={28}
			onclick={() => copy(value, key)}
			style="color:{copied === key ? 'var(--green-400)' : ''}"
		>
			<Icon n={copied === key ? 'check' : 'copy'} s={13} />
		</IconBtn>
	</div>
{/snippet}

{#snippet taskCard(t: Task)}
	{const s = $derived(STATUS_MAP[t.status])}
	{const meta = $derived(metaFor(t))}
	<div
		style="border-radius:var(--radius-md);background:var(--surface-raised);border:var(--line-width) solid var(--border-default);border-left:{t.status ===
		'ready'
			? 'calc(var(--line-width) * 2) solid var(--agent-500)'
			: 'var(--line-width) solid var(--border-default)'};padding:10px 11px"
	>
		<div style="display:flex;align-items:center;gap:8px">
			<Icon n={s.icon} s={13} color={iconColor(t.status)} />
			<span
				style="flex:1;min-width:0;font-size:13px;font-weight:500;color:var(--text-primary);line-height:1.45;overflow-wrap:anywhere"
				{@attach fromAction(tip, () => t.prompt)}>{t.prompt}</span
			>
			{#if t.status !== 'ready'}
				<IconBtn title="Remove from queue" size={24} data-tone="quiet" onclick={() => dismissTask(t.id)}>
					<Icon n="x" s={13} />
				</IconBtn>
			{/if}
		</div>
		<div style="margin:7px 0 0 21px">
			<Badge tone={s.tone as 'neutral' | 'agent' | 'success' | 'danger'} dot={t.status === 'working'}>{s.label}</Badge>
		</div>
		{#if meta}
			<div data-selectable style="font-size:var(--text-sm);color:var(--text-muted);margin-top:7px;padding-left:21px">
				{t.status === 'queued' ? (connected ? 'Waiting for your agent to start' : 'Waiting for an agent') : meta}
			</div>
		{/if}
		{#if t.status === 'working'}
			<div style="margin-top:9px;padding-left:21px">
				<div
					style="position:relative;height:5px;border-radius:999px;background:var(--surface-inset);overflow:hidden;border:var(--line-width) solid var(--border-subtle)"
				>
					<div
						class="kerf-sweep"
						style="position:absolute;top:0;bottom:0;width:30%;background:linear-gradient(90deg, transparent, var(--agent-400), transparent)"
					></div>
				</div>
			</div>
		{/if}
		{#if t.status === 'ready'}
			{#if staged && readyCard(t, staged) === 'reviewing'}
				<div style="font-size:12px;color:var(--agent-300);margin-top:8px;padding-left:21px">
					{staged.diff.entries.length} proposed change{staged.diff.entries.length === 1 ? '' : 's'} in the review above — apply or discard them there
				</div>
			{:else}
				<div style="display:flex;gap:7px;margin-top:11px;padding-left:21px">
					<Btn variant="primary" size="sm" style="flex:1" onclick={() => resolveReady(t.id)}>Apply</Btn>
					<Btn size="sm" style="flex:1" onclick={() => dismissTask(t.id)}>Dismiss</Btn>
				</div>
			{/if}
		{/if}
	</div>
{/snippet}

<div
	role="presentation"
	bind:clientHeight={panelHeight}
	oncontextmenu={onAgentContextMenu}
	style="flex:1;min-height:0;background:var(--surface-panel);display:flex;flex-direction:column;overflow:hidden"
>
	<!-- One status line, not an `idle` badge over a "No agent connected" row. -->
	<div
		style="height:36px;flex:none;display:flex;align-items:center;gap:8px;padding:0 8px 0 var(--panel-pad);border-bottom:var(--line-width) solid var(--border-default)"
	>
		{#if line.working}
			<span class="kerf-spin" style="display:inline-flex;color:var(--agent-300)"><Icon n="loader" s={14} /></span>
		{:else}
			<Icon n={line.tone === 'danger' ? 'circle-alert' : 'plug'} s={14} color={line.tone === 'agent' ? 'var(--agent-300)' : line.tone === 'danger' ? 'var(--red-400)' : 'var(--text-muted)'} />
		{/if}
		<span
			role={line.tone === 'danger' ? 'alert' : 'status'}
			data-testid="agent-line"
			style="flex:1;min-width:0;font-size:12px;color:{line.tone === 'danger' ? 'var(--text-primary)' : 'var(--text-secondary)'};white-space:nowrap;overflow:hidden;text-overflow:ellipsis"
			{@attach fromAction(tip, () => lineDetail ? `${line.text} — ${lineDetail}` : line.text)}
			>{line.text}{#if lineDetail}<span style="color:var(--text-muted)">{` · ${lineDetail}`}</span>{/if}</span
		>
		{#if serverError && !chatMode}
			<!-- The endpoint is down: the setup card cannot help, the address and the switch are in Settings. -->
			<Btn variant="ghost" size="sm" data-testid="agent-fix" title="The address and the switch for the agent endpoint" onclick={() => settings.openSection('agent')}>Fix in Settings</Btn>
		{:else if !serverError}
			<Btn
				variant="ghost"
				size="sm"
				aria-expanded={agent.connectOpen}
				aria-controls="agent-connect"
				data-testid="agent-connect-toggle"
				title="How to point an agent at this app"
				onclick={toggleConnect}>{connected ? 'Connection' : 'Connect'}</Btn
			>
		{/if}
	</div>

	{#if !settings.agentReview}
		<!-- Review is the safety the Agent settings can turn off; the panel says so while it is. -->
		<div
			role="status"
			data-testid="review-off-note"
			style="flex:none;display:flex;align-items:center;gap:8px;padding:6px var(--panel-pad);background:color-mix(in srgb,var(--orange-400) 12%,transparent);border-bottom:var(--line-width) solid color-mix(in srgb,var(--orange-400) 35%,transparent);font-size:12px;line-height:1.4;color:var(--text-primary)"
		>
			<Icon n="alert-triangle" s={13} color="var(--orange-400)" />
			<span style="flex:1;min-width:0">{reviewOffNote(staged !== null)}</span>
			<Btn variant="ghost" size="sm" onclick={() => settings.openSection('agent')}>Turn on</Btn>
		</div>
	{/if}

	<div bind:this={scroller} onscroll={onScroll} style="flex:1;min-height:0;overflow-y:auto;scroll-padding-top:34px;padding:0 var(--panel-pad) var(--panel-pad);display:flex;flex-direction:column;gap:12px">
		<!-- Two parts, one scroll: the agent's, and the project's edit history. The tabs are where each starts. -->
		<div class="tabs" role="group" aria-label="Sections of the panel">
			<button type="button" class="tab" aria-current={atHistory ? undefined : 'location'} onclick={showAgent}>Agent</button>
			<button type="button" class="tab" data-testid="history-tab" aria-current={atHistory ? 'location' : undefined} onclick={showHistory}
				>History<span class="count">{editor.history.length}{editor.historyMore ? '+' : ''}</span></button
			>
		</div>

		<!-- how to connect an agent: under the status line it answers -->
		{#if agent.connectOpen && !serverError}
			<div
				id="agent-connect"
				data-testid="agent-connect"
				bind:this={connectEl}
				style="flex:none;border-radius:var(--radius-md);background:var(--surface-raised);border:var(--line-width) solid var(--border-default);padding:10px 11px;display:flex;flex-direction:column;gap:10px"
			>
				<div style="display:flex;align-items:center;gap:8px">
					<span
						aria-hidden="true"
						style="flex:none;width:8px;height:8px;border-radius:50%;box-sizing:border-box;{link.kind === 'connected'
							? 'background:var(--agent-400);box-shadow:0 0 8px var(--agent-400)'
							: 'border:2px solid var(--text-muted)'}"
					></span>
					<span role="status" data-testid="connect-state" style="flex:1;font-size:13px;font-weight:600;color:{link.kind === 'connected' ? 'var(--agent-300)' : 'var(--text-primary)'}">{link.title}</span>
					<IconBtn title="Hide the setup" size={24} data-tone="quiet" onclick={() => (agent.connectOpen = false)}><Icon n="x" s={13} /></IconBtn>
				</div>
				<div style="font-size:12px;color:var(--text-secondary);line-height:1.5">{agentPurpose(settings.agentReview)}</div>
				<div style="font-size:12px;color:var(--text-muted);line-height:1.5">{link.hint}</div>
				{#if mcpInfo}
					<McpConnect info={mcpInfo} bind:revealed compact />
				{:else}
					<div>
						<div style="font-size:12px;color:var(--text-muted);line-height:1.5;margin-bottom:6px">
							Point any MCP client at this local endpoint:
						</div>
						{@render copyRow(endpoint, 'endpoint')}
					</div>
				{/if}
				<div style="font-size:12px;color:var(--text-muted);line-height:1.5">
					The address, the access token and whether you review the agent’s edits live in <button
						type="button"
						onclick={() => settings.openSection('agent')}
						style="background:none;border:none;padding:0;cursor:pointer;color:var(--kerf-300);font:inherit;text-decoration:underline"
						>Settings › Agent</button
					>.
				</div>
			</div>
		{/if}

		<!-- the agent's pending proposal -->
		{#if staged}
			<div
				data-testid="proposal-card"
				style="flex:none;border-radius:var(--radius-md);background:var(--surface-raised);border:var(--line-width) solid var(--agent-border);border-left:calc(var(--line-width) * 2) solid var(--agent-500);overflow:clip"
			>
				<div style="display:flex;align-items:center;gap:8px;padding:{compact ? '8px 10px 0' : '10px 11px 0'}">
					<Icon n="git-pull-request-arrow" s={14} color="var(--agent-300)" />
					<span
						class="one-line"
						style="flex:1;min-width:0;font-size:13px;font-weight:600;color:var(--text-primary)"
						{@attach fromAction(tip, () => compact && staged.note ? staged.note : undefined)}>{compact && staged.note ? staged.note : 'Proposed changes'}</span
					>
					<Badge tone="agent">review</Badge>
				</div>
				<div style="padding:{compact ? '2px 10px 0 32px' : '5px 11px 0 32px'};display:flex;flex-direction:column;gap:2px">
					{#if staged.note && !compact}
						<div style="font-size:12px;color:var(--text-secondary)">{staged.note}</div>
					{/if}
					<div
						data-testid="proposal-headline"
						class={{ 'one-line': compact }}
						style="font-size:{compact ? 'var(--text-xs)' : '12px'};color:var(--text-muted);line-height:1.45"
						{@attach fromAction(tip, () => compact ? headline.join(' · ') : undefined)}
					>
						<span style="color:var(--text-secondary);font-weight:600">{headline[0]}</span>{#each headline.slice(1) as part, i (i)}<span aria-hidden="true">{' · '}</span><span style="font-family:{compact ? 'inherit' : 'var(--font-mono)'};font-variant-numeric:tabular-nums;overflow-wrap:anywhere">{part}</span>{/each}
					</div>
				</div>

				{#if warning}
					<!-- What applying would do that the user should know first. It is the first thing under the header, so at the smallest
					     panel its buttons are on screen without scrolling. -->
					<div
						role="alert"
						data-testid={staged.stale ? 'stale-note' : 'back-note'}
						class="warning"
						style="margin:{compact ? '7px 8px 0' : '9px 11px 0'};padding:{compact ? '6px 8px' : '8px 10px'};font-size:{compact ? 'var(--text-xs)' : '12px'}"
						data-stale={staged.stale ? '' : undefined}
					>
						<div style="display:flex;align-items:center;gap:6px;font-weight:600;color:var(--text-primary);font-size:{compact ? '12px' : '12px'}">
							<Icon n="alert-triangle" s={13} color={staged.stale ? 'var(--diff-remove)' : 'var(--orange-400)'} />{warning.title}
						</div>
						{#if warning.body}<div>{warning.body}</div>{/if}
						{#if warning.drops}<div data-testid="drops-note">{warning.drops}</div>{/if}
						{#if warning.back || warning.forward}
							<div style="display:flex;flex-wrap:wrap;gap:6px">
								{#if warning.back}
									<Btn size="sm" icon="rotate-ccw" iconSize={12} data-testid="stale-back" title={warning.back.tip} onclick={() => void returnToProposalBase()}>{warning.back.label}</Btn>
								{/if}
								{#if warning.forward}
									<Btn size="sm" icon="redo" iconSize={12} data-testid="go-forward" title={warning.forward.tip} onclick={() => void goForwardToLatest()}>{warning.forward.label}</Btn>
								{/if}
							</div>
						{/if}
					</div>
				{/if}

				<!-- Picking: tick the changes to apply only those (`review-picks.ts`); a picture and its sound go together. -->
				<div
					data-testid="pick-line"
					style="margin:{compact ? '6px 10px 0 32px' : '8px 11px 0 32px'};display:flex;align-items:center;gap:8px;font-size:{compact ? 'var(--text-xs)' : '12px'};color:var(--text-muted);line-height:1.45"
				>
					<span class={{ 'one-line': compact && picks.size === 0 }} style="flex:1;min-width:0">{pickLine(picks.size, along.size, pickable.length, compact)}</span>
					{#if picks.size > 0}
						<Btn variant="ghost" size="sm" onclick={() => agent.clearPicks()}>Clear</Btn>
					{/if}
				</div>

				<div style="padding:{compact ? '6px 10px 8px 10px' : '8px 11px 10px 11px'};display:flex;flex-direction:column;gap:{compact ? '5px' : '9px'}">
					{#each groups as group (group.label)}
						{const gids = $derived(group.entries.map(entryId))}
						{const gstate = $derived(groupState(gids, picks))}
						<div>
							<!-- A checkbox's words set in the headings' small caps: the group it ticks is named as its heading is. -->
							<label
								style="display:flex;align-items:center;gap:7px;margin-bottom:{compact
									? '1px'
									: '4px'};cursor:pointer;font:var(--type-overline);letter-spacing:var(--tracking-caps);text-transform:uppercase;color:var(--text-muted)"
							>
								<input
									type="checkbox"
									checked={gstate === 'all'}
									indeterminate={gstate === 'some'}
									aria-label="Pick every change under {group.label}"
									onchange={() => agent.togglePickGroup(gids)}
									style="accent-color:var(--agent-500);cursor:pointer;margin:0"
								/>
								{group.label}
							</label>
							<div style="display:flex;flex-direction:column;gap:2px">
								{#each group.entries as e, i (`${e.kind}-${i}-${e.summary}`)}
									{const tone = $derived(polarity(e.kind))}
									{const id = $derived(entryId(e))}
									{const comes = $derived(along.get(id))}
									{const words = $derived(changeLine(e, editor.fps, timeDisplay.mode))}
									<div style="display:flex;gap:6px;align-items:flex-start">
										<input
											type="checkbox"
											checked={picks.has(id) || comes !== undefined}
											disabled={comes !== undefined}
											aria-label="Pick: {words.summary}"
											data-testid="pick-{id}"
											onchange={() => agent.togglePick(id)}
											style="accent-color:var(--agent-500);cursor:pointer;margin:6px 0 0;flex:none"
										/>
										<div style="flex:1;min-width:0">
											<button
												onclick={() => void inspectChange(e)}
												disabled={e.at == null && !e.clip_id && !e.overlay_id}
												{@attach fromAction(tip, () => `${e.at == null && !e.clip_id && !e.overlay_id ? '' : 'Look at this change: '}${words.summary}${words.detail ? ` · ${words.detail}` : ''}`)}
												style="display:flex;gap:7px;align-items:baseline;width:100%;text-align:left;padding:3px 4px;border:none;border-radius:var(--radius-sm);background:transparent;color:inherit;cursor:{e.at ==
												null && !e.clip_id && !e.overlay_id
													? 'default'
													: 'pointer'}"
											>
												<span
													style="flex:none;width:9px;font-family:var(--font-mono);font-size:12px;color:{polarityTint[tone]}"
													>{polarityMark[tone]}</span
												>
												<span class={{ 'one-line': compact }} style="flex:1;min-width:0;font-size:12px;line-height:1.45;color:var(--text-secondary)">
													{words.summary}
													{#if words.detail && !compact}<span style="color:var(--text-muted)"> · {words.detail}</span>{/if}
												</span>
											</button>
											{#if comes}
												<div data-testid="comes-along" style="padding:0 4px 3px 20px;font-size:11px;line-height:1.4;color:var(--agent-300)">
													Comes along — {comes}
												</div>
											{/if}
										</div>
									</div>
								{/each}
							</div>
						</div>
					{/each}
					{#if (staged.asset_changes ?? []).length > 0}
						<div>
							<SectionHead label="Library" rule={false} />
							<div style="display:flex;flex-direction:column;gap:2px">
								{#each staged.asset_changes ?? [] as c (c.id)}
									<label style="display:flex;gap:6px;align-items:flex-start;cursor:pointer">
										<input
											type="checkbox"
											checked={picks.has(c.id)}
											aria-label="Pick: {c.summary}"
											onchange={() => agent.togglePick(c.id)}
											style="accent-color:var(--agent-500);cursor:pointer;margin:6px 0 0;flex:none"
										/>
										<span style="flex:1;min-width:0;padding:3px 4px;font-size:12px;line-height:1.45;color:var(--text-secondary)">{c.summary}</span>
									</label>
								{/each}
							</div>
						</div>
					{/if}
					{#if (staged.undo_depth ?? 0) > 0}
						<!-- The agent's own steps can be taken back one at a time, inside the proposal; the cut is not touched. -->
						<div style="display:flex;align-items:center;gap:8px;padding-top:7px;border-top:var(--line-width) solid var(--border-subtle);font-size:12px;color:var(--text-muted);line-height:1.4">
							<span style="flex:1;min-width:0">Last step: <span style="color:var(--text-secondary)">{staged.edits[staged.edits.length - 1] ?? 'the agent’s last step'}</span></span>
							<Btn
								variant="ghost"
								size="sm"
								icon="undo"
								iconSize={12}
								data-testid="proposal-undo-step"
								title={{ text: 'Take that step back out of the proposal', detail: 'Inside the proposal only — your cut is not touched' }}
								onclick={() => void undoProposalStep()}>Undo step</Btn
							>
						</div>
					{/if}
				</div>
			</div>
		{:else if editor.discarded}
			<!-- A proposal thrown away can be brought back until another one is staged. -->
			<div
				data-testid="discarded-card"
				style="flex:none;display:flex;flex-direction:column;gap:7px;padding:9px 11px;border-radius:var(--radius-md);background:var(--surface-inset);border:var(--line-width) dashed var(--border-strong)"
			>
				<div style="display:flex;align-items:center;gap:10px">
					<Icon n="history" s={14} color="var(--text-muted)" />
					<span style="flex:1;min-width:0;font-size:12px;line-height:1.45;color:var(--text-secondary)">
						You discarded {changeWord(editor.discarded.diff.entries.length + (editor.discarded.asset_changes ?? []).length)}{editor.discarded.note
							? ` — ${editor.discarded.note}`
							: ''}.{editor.discarded.stale ? ' The timeline has changed since.' : ''}
					</span>
					<Btn variant="secondary" size="sm" icon="rotate-ccw" iconSize={12} data-testid="restore-discarded" onclick={() => void restoreProposal()}>Restore</Btn>
				</div>
				<div style="padding-left:24px;font-size:12px;line-height:1.45;color:var(--text-muted)">
					Restore brings it back for review, until the agent proposes something new.
				</div>
			</div>
		{/if}

		<!-- who does the work: the assistant Kerf runs itself, or an agent that connects and takes tasks -->
		<div style="flex:none;display:flex;align-items:center;gap:8px">
			<span style="font-size:12px;color:var(--text-muted)">Work with</span>
			<ChoiceChips
				label="Who does the work"
				testid="agent-mode"
				value={mode}
				options={[
					{ value: 'chat', label: 'Kerf’s assistant', hint: workWithHint(chat.destination?.provider ?? null) },
					{ value: 'queue', label: 'External agent', hint: 'Queue tasks for an agent that connects over MCP' }
				]}
				onpick={(m: AgentMode) => (chat.choice = m)}
			/>
		</div>

		{#if chatMode}
			<AgentChat {scroller} />
		{:else}
			<!-- queue -->
			<div style="flex:none">
				{@render secHead('Queue', agent.summary)}
				<div style="display:flex;flex-direction:column;gap:8px">
					{#if queue.length === 0}
						<div
							data-testid="queue-empty"
							style="display:flex;flex-direction:column;align-items:center;gap:7px;padding:22px 16px;border-radius:var(--radius-md);border:var(--line-width) dashed var(--border-strong);background:var(--surface-inset);text-align:center"
						>
							<Icon n="list-plus" s={20} color="var(--text-muted)" />
							<div style="font-size:12px;color:var(--text-secondary)">No tasks queued</div>
							<div style="font-size:12px;color:var(--text-muted);line-height:1.5">
								{connected ? queueEmptyHint(settings.agentReview) : QUEUE_EMPTY_NO_AGENT}
							</div>
							{#if !connected && !serverError && !agent.connectOpen}
								<Btn size="sm" icon="plug" data-testid="queue-connect" onclick={openConnect}>Connect an agent</Btn>
							{/if}
						</div>
					{:else}
						{#each queue as t (t.id)}
							{@render taskCard(t)}
						{/each}
						{#if agent.more}
							<Btn variant="ghost" size="sm" data-testid="tasks-older" onclick={() => void agent.showOlder()}>Show older tasks</Btn>
						{/if}
					{/if}
				</div>
			</div>
		{/if}

		<!-- One-click edits. Open by default: for most cuts these chips are the
		     whole reason to open the panel, and an agent is optional. -->
		<div style="flex:none">
			<button
				aria-expanded={quickOpen}
				aria-controls="agent-quick-edits"
				aria-label="Quick edits"
				onclick={() => (quickOpen = !quickOpen)}
				style="display:grid;width:100%;margin-bottom:9px;padding:0;background:transparent;border:none;cursor:pointer;text-align:left"
			>
				<SectionHead label="Quick edits" as="span">
					<Icon n={quickOpen ? 'chevron-up' : 'chevron-down'} s={14} color="var(--text-muted)" />
				</SectionHead>
			</button>
			{#if quickOpen}
				<div id="agent-quick-edits" style="display:flex;flex-direction:column;gap:8px">
					<div style="font-size:12px;color:var(--text-muted);line-height:1.45">
						<Icon n="play" s={11} style="vertical-align:-1px" /> runs now and lands in your history ·
						<Icon n="list-plus" s={11} style="vertical-align:-1px" /> {asksAssistant ? assistantChipLegend(settings.agentReview) : queuedChipLegend(settings.agentReview)}
					</div>
					<div style="display:flex;flex-wrap:wrap;gap:6px">
						{#each [true, false] as local (local)}
							{#each PRESETS.filter((p) => isLocalPreset(p) === local) as p (p)}
								{const held = $derived(heldWhilePreviewing(p, editor.previewingStaged))}
								<Btn
									size="sm"
									disabled={disabled || held}
									icon={local ? 'play' : 'list-plus'}
									iconSize={12}
									title={held
										? QUICK_EDIT_HELD
										: { text: `${local ? 'Run now' : handOff}: ${p}`, detail: targetNote(p, target) }}
									onclick={() => runPreset(p)}>{p}</Btn
								>
							{/each}
						{/each}
					</div>
					{#if target}
						<div data-quick-target style="font-size:12px;color:var(--text-muted);line-height:1.45">
							Remove silences acts on <span style="color:var(--text-secondary)">{target.name}</span> — the footage of the selected clip, else the selected media.
						</div>
					{/if}
				</div>
			{/if}
		</div>

		<!-- history: the edit log of the project, in its own section — the Edit menu brings it up by `data-history` -->
		<section bind:this={historyEl} data-history aria-labelledby="agent-history-h" style="flex:none;scroll-margin-top:34px">
			{@render secHead('History', `${editor.history.length}${editor.historyMore ? '+' : ''} edit${editor.history.length === 1 && !editor.historyMore ? '' : 's'}`, 'agent-history-h')}
			<div style="display:flex;align-items:center;gap:12px;margin:-3px 0 8px;font-size:11px;color:var(--text-muted)">
				<span style="display:inline-flex;align-items:center;gap:5px"><Icon n="hand" s={11} color={sourceTint.user} />You</span>
				{#if agentMade}<span style="display:inline-flex;align-items:center;gap:5px"><Icon n="plug" s={11} color={sourceTint.agent} />Agent</span>{/if}
				<span style="display:inline-flex;align-items:center;gap:5px"><Icon n="history" s={11} color={sourceTint.system} />Kerf</span>
			</div>
			{#if backNote(branch)}
				<div
					data-testid="history-back-note"
					role="status"
					style="margin-bottom:8px;padding:7px 9px;border-radius:var(--radius-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-default);font-size:12px;line-height:1.45;color:var(--text-secondary)"
				>
					{backNote(branch)}
				</div>
			{/if}
			<ol style="list-style:none;margin:0;padding:0;display:flex;flex-direction:column;gap:1px">
				{#each view.rows as rev, at (rev.seq)}
					<li
						data-state={rev.state}
						data-source={rev.source}
						aria-current={rev.state === 'current' ? 'step' : undefined}
						style="border-radius:var(--radius-sm);border-left:calc(var(--line-width) * 2) solid {rev.source === 'agent' ? 'var(--agent-500)' : 'transparent'};{rev.state === 'current'
							? 'background:var(--surface-raised)'
							: ''}"
					>
						<div style="display:flex;gap:9px;align-items:center;padding:6px 4px 6px 6px">
							<Icon n={sourceIcon[rev.source]} s={13} color={sourceTint[rev.source]} style="flex:none" />
							<button
								onclick={() => toggleRevision(rev.seq)}
								aria-expanded={openRevision === rev.seq}
								{@attach fromAction(tip, () => 'What this edit changed')}
								style="flex:1;min-width:0;text-align:left;background:none;border:none;padding:0;cursor:pointer"
							>
								<div
									style="font-size:12px;line-height:1.35;color:{rev.state === 'undone' ? 'var(--text-secondary)' : 'var(--text-primary)'};white-space:nowrap;overflow:hidden;text-overflow:ellipsis;{rev.state === 'undone'
										? 'text-decoration:line-through;text-decoration-color:var(--text-muted)'
										: ''}"
								>
									{rev.label}
								</div>
								<div style="font-size:var(--text-xs);color:{rev.source === 'agent' ? 'var(--agent-300)' : 'var(--text-muted)'}" {@attach fromAction(tip, () => rev.at)}>
									{rev.who}{relativeTime(rev.iso, now) ? ` · ${relativeTime(rev.iso, now)}` : ''}{rev.state === 'undone' ? ' · undone' : ''}
								</div>
							</button>
							{#if rev.state === 'current'}
								<Badge tone="success" dot>now</Badge>
							{:else}
								<Btn
									variant="ghost"
									size="sm"
									icon={rev.state === 'undone' ? 'redo' : 'rotate-ccw'}
									iconSize={12}
									data-testid="history-go"
									aria-label={goName(rev)}
									title={goTip(rev.state, at)}
									onclick={() => void goTo(rev)}>{goLabel(rev.state)}</Btn
								>
							{/if}
						</div>
						{#if openRevision === rev.seq}
							{const d = $derived(revisionDiffs[rev.seq])}
							<div style="padding:2px 4px 8px 26px;display:flex;flex-direction:column;gap:2px">
								{#if d === undefined}
									<span style="font-size:12px;color:var(--text-muted)">Reading the change…</span>
								{:else if d === null}
									<span style="font-size:12px;color:var(--text-muted)"
										>Change details are available in the desktop app.</span
									>
								{:else if d.entries.length === 0}
									<span style="font-size:12px;color:var(--text-muted)">Changed nothing.</span>
								{:else}
									<span style="font-family:var(--font-mono);font-size:var(--text-xs);color:var(--text-muted)"
										>{headlineParts(d, editor.fps, timeDisplay.mode).join(' · ')}</span
									>
									{#each d.entries as e, i (`${rev.seq}-${i}`)}
										{const words = $derived(changeLine(e, editor.fps, timeDisplay.mode))}
										<span style="display:flex;gap:6px;align-items:baseline">
											<span
												style="flex:none;width:9px;font-family:var(--font-mono);font-size:12px;color:{polarityTint[
													polarity(e.kind)
												]}">{polarityMark[polarity(e.kind)]}</span
											>
											<span style="flex:1;min-width:0;font-size:12px;line-height:1.45;color:var(--text-secondary)"
												>{words.summary}{#if words.detail}<span style="color:var(--text-muted)"> · {words.detail}</span>{/if}</span
											>
										</span>
									{/each}
								{/if}
							</div>
						{/if}
					</li>
				{/each}
			</ol>
			{#if view.more > 0}
				<Btn variant="ghost" size="sm" data-testid="history-more" onclick={() => (shown += ROWS_SHOWN)}>Show {Math.min(view.more, ROWS_SHOWN)} more of the {view.rows.length + view.more} read</Btn>
			{/if}
			{#if editor.historyMore}
				<Btn variant="ghost" size="sm" data-testid="history-older" onclick={() => void editor.showOlderHistory()}>Show older edits</Btn>
			{/if}
		</section>
	</div>

	<!-- The review actions are the panel's, not the card's: pinned under the scrolling list, so Apply is on
	     screen whatever the list holds and whichever of the sections above is open (at 1280×720 the setup
	     card and a long list pushed it below the fold). Preview, Apply, Discard: the same three, in the same
	     order, as the bar over the timeline (`ProposalActions`). -->
	{#if staged}
		<div
			data-review-actions
			style="flex:none;display:flex;align-items:center;padding:6px var(--panel-pad);background:var(--surface-raised);border-top:var(--line-width) solid var(--agent-border)"
		>
			<div style="flex:1;min-width:0"><ProposalActions fill /></div>
		</div>
	{/if}

	<!-- add task -->
	{#if chatMode}
		<AgentChatComposer {panelHeight} />
	{:else}
		<div
			style="flex:none;padding:6px var(--panel-pad);border-top:var(--line-width) solid var(--border-default);background:var(--surface-app);display:flex;flex-direction:column;gap:6px"
		>
			<div
				class="k-field"
				{@attach fromAction(tip, () => composerHint)}
				style="display:flex;align-items:center;gap:8px;height:32px;padding:0 4px 0 10px;background:var(--surface-inset);border:var(--line-width) solid var(--input);border-radius:var(--radius-sm);opacity:{disabled
					? 0.5
					: 1}"
			>
				<Icon n="list-plus" s={14} color="var(--text-muted)" />
				<input
					{disabled}
					bind:value={draft}
					onkeydown={onInputKey}
					aria-label="Task for your agent"
					aria-describedby="agent-composer-hint"
					placeholder="Describe a task for your agent…"
					style="flex:1;min-width:0;background:none;border:none;outline:none;color:var(--text-primary);font-family:var(--font-sans);font-size:13px"
				/>
				<IconBtn
					title="Queue task for agent"
					size={24}
					disabled={disabled || !draft.trim()}
					onclick={submit}
					style="color:{draft.trim() ? 'var(--kerf-300)' : ''}"
				>
					<Icon n="corner-down-left" s={14} />
				</IconBtn>
			</div>
			<span
				id="agent-composer-hint"
				class={showComposerHint(panelHeight) ? '' : 'sr-only'}
				style={showComposerHint(panelHeight) ? 'font-size:12px;color:var(--text-muted);line-height:1.4' : undefined}
			>
				{composerHint}
			</span>
		</div>
	{/if}
</div>

<style>
	/* The panel's two parts, one scroll: tabs that stay under the status line and jump to where each starts. */
	.tabs {
		position: sticky;
		top: 0;
		z-index: 2;
		flex: none;
		display: flex;
		gap: 2px;
		/* Out to the panel's edges past the scroll's inset; a tab's words start where the content below them does. */
		margin: 0 calc(var(--panel-pad) * -1);
		padding: 0 calc(var(--panel-pad) - 8px);
		height: 28px;
		align-items: stretch;
		background: var(--surface-panel);
		border-bottom: var(--line-width) solid var(--border-subtle);
	}
	.tab {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 0 8px;
		background: none;
		border: none;
		border-bottom: 2px solid transparent;
		margin-bottom: -1px;
		color: var(--text-muted);
		font: inherit;
		font-size: 12px;
		font-weight: 500;
		cursor: pointer;
	}
	.one-line {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* The warning over a card's list: red while the cut has changed since the proposal, amber while it only is stepped back. */
	.warning {
		display: flex;
		flex-direction: column;
		gap: 5px;
		border-radius: var(--radius-sm);
		background: var(--warning-surface);
		border: var(--line-width) solid var(--orange-400);
		color: var(--text-secondary);
		line-height: 1.45;
	}
	.warning[data-stale] {
		background: var(--diff-remove-surface);
		border-color: var(--diff-remove);
	}
	.tab:hover {
		color: var(--text-primary);
	}
	.tab[aria-current='location'] {
		color: var(--text-primary);
		border-bottom-color: var(--kerf-500);
	}
	.count {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--text-muted);
	}
</style>
