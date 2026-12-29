<script lang="ts">
	// The assistant's half of the Agent panel: the conversation with Kerf's own agent, or, before there is one, how to get
	// started. The loop runs in the backend with the provider the settings name (`crates/kerf-app/src/agent/`); this draws what it reports
	// (`agent-chat.svelte.ts`). A tool call is a row that opens to the call's input and answer; what the assistant changes
	// goes into the proposal card above, like any agent's edits.
	import Icon from './Icon.svelte';
	import Btn from './Btn.svelte';
	import SectionHead from './SectionHead.svelte';
	import { chat } from '#lib/agent-chat.svelte';
	import { agent } from '#lib/agent.svelte';
	import { settings } from '#lib/settings.svelte';
	import { agentPurpose } from '#lib/agent-status';
	import { EXAMPLE_PROMPTS, contextLabel, hasDetail, picturesNote, toolDetail, toolLabel } from '#lib/agent-chat';
	import { missingCopy, privacyNote } from '#lib/agent-provider';
	import type { ChatItem, ChatLevel, ChatToolStatus } from '#lib/types';

	let { scroller = null }: { scroller?: HTMLElement | null } = $props();

	const items = $derived(chat.state.items);
	const last = $derived(items.at(-1));
	const context = $derived(contextLabel(chat.state.usage));
	/** What has to be filled in before anything can be sent, in words for the provider in use. */
	const provider = $derived(chat.provider);
	const setup = $derived(provider?.missing ? missingCopy(provider.missing, provider) : null);
	/** Nothing on screen says the assistant is at work: the last thing is the user's words, a finished call or a notice. */
	const waiting = $derived(chat.running && (!last || last.kind !== 'assistant') && !(last?.kind === 'tool' && last.status === 'running'));

	let open = $state<Record<string, boolean>>({});
	function toggle(id: string) {
		open[id] = !open[id];
	}

	const TOOL_ICON: Record<ChatToolStatus, { n: string; color: string }> = {
		running: { n: 'loader', color: 'var(--agent-300)' },
		done: { n: 'check', color: 'var(--green-400)' },
		failed: { n: 'circle-alert', color: 'var(--red-400)' },
		cancelled: { n: 'x', color: 'var(--text-muted)' }
	};
	const NOTICE: Record<ChatLevel, { n: string; color: string; fill: string }> = {
		info: { n: 'info', color: 'var(--text-muted)', fill: 'var(--surface-inset)' },
		warn: { n: 'alert-triangle', color: 'var(--orange-400)', fill: 'color-mix(in srgb,var(--orange-400) 12%,transparent)' },
		error: { n: 'circle-alert', color: 'var(--red-400)', fill: 'color-mix(in srgb,var(--red-400) 12%,transparent)' }
	};

	// Stay at the end of the conversation while it grows, unless the user has scrolled up to read (or to the proposal above): a
	// message they just sent always brings it back. Measured before the page updates, scrolled after.
	let tail = $state<HTMLElement | null>(null);
	let stick = false;
	$effect.pre(() => {
		void chat.state.seq;
		if (!tail || !scroller) return;
		const mine = chat.state.items.at(-1)?.kind === 'user';
		stick = mine || tail.getBoundingClientRect().bottom <= scroller.getBoundingClientRect().bottom + 48;
	});
	$effect(() => {
		void chat.state.seq;
		if (stick && tail && (chat.state.running || chat.state.items.at(-1)?.kind === 'user')) tail.scrollIntoView({ block: 'nearest' });
	});

	async function startOver() {
		if (await chat.reset()) open = {};
	}

	function ask(text: string) {
		chat.draft = text;
		void chat.send();
	}

	function openConnect() {
		chat.choice = 'queue';
		agent.connectOpen = true;
	}
</script>

{#snippet toolRow(item: Extract<ChatItem, { kind: 'tool' }>)}
	{const icon = $derived(TOOL_ICON[item.status])}
	{const detail = $derived(hasDetail(item))}
	{const shown = $derived(detail && open[item.id])}
	{const more = $derived(toolDetail(item))}
	<div data-testid="chat-tool" data-status={item.status}>
		<button
			type="button"
			class="tool"
			disabled={!detail}
			aria-expanded={detail ? !!shown : undefined}
			onclick={() => toggle(item.id)}
		>
			{#if item.status === 'running'}
				<span class="kerf-spin" style="display:inline-flex;color:{icon.color}"><Icon n={icon.n} s={12} /></span>
			{:else}
				<Icon n={icon.n} s={12} color={icon.color} />
			{/if}
			<span class="one-line" style="flex:1;min-width:0;font-size:12px;color:var(--text-secondary)">{toolLabel(item)}</span>
			{#if detail}<Icon n={shown ? 'chevron-down' : 'chevron-right'} s={12} color="var(--text-muted)" />{/if}
		</button>
		{#if shown}
			<div style="padding:2px 6px 8px 25px;display:flex;flex-direction:column;gap:6px">
				{#if more.input}
					<pre data-selectable data-testid="chat-tool-input" class="code">{more.input}</pre>
				{/if}
				{#if more.output}
					<pre data-selectable data-testid="chat-tool-output" class="code">{more.output}</pre>
				{/if}
				{#if picturesNote(item.images)}
					<div style="font-size:var(--text-xs);color:var(--text-muted)">{picturesNote(item.images)}</div>
				{/if}
			</div>
		{/if}
	</div>
{/snippet}

<div data-testid="agent-chat" style="flex:none">
	<SectionHead label="Assistant">
		{#if context}<span data-testid="chat-context" style="font-size:var(--text-sm);color:var(--text-muted)">{context}</span>{/if}
		{#if items.length > 0}
			<Btn
				variant="ghost"
				size="sm"
				icon="rotate-ccw"
				iconSize={12}
				data-testid="chat-new"
				disabled={chat.running}
				title={chat.running ? 'Stop the assistant first' : 'Clear the conversation and start a new one'}
				onclick={startOver}>New chat</Btn
			>
		{/if}
	</SectionHead>

	{#if chat.loaded && provider && items.length === 0}
		{#if setup}
			<div
				data-testid="chat-empty-setup"
				data-missing={provider.missing}
				style="display:flex;flex-direction:column;align-items:center;gap:8px;padding:20px 16px;border-radius:var(--radius-md);border:var(--line-width) dashed var(--border-strong);background:var(--surface-inset);text-align:center"
			>
				<Icon n="sparkles" s={20} color="var(--text-muted)" />
				<div style="font-size:13px;color:var(--text-primary);font-weight:500">Ask Kerf to edit for you</div>
				<div style="font-size:12px;color:var(--text-muted);line-height:1.5;overflow-wrap:anywhere">{setup.ask}</div>
				<div style="display:flex;flex-wrap:wrap;justify-content:center;gap:6px">
					<Btn
						variant="primary"
						size="sm"
						icon={provider.missing === 'key' ? 'lock' : 'settings'}
						iconSize={12}
						data-testid="chat-setup"
						onclick={() => settings.openSection('agent', setup.row)}>{setup.button}</Btn
					>
					<Btn size="sm" icon="plug" iconSize={12} data-testid="chat-connect-external" onclick={openConnect}>Connect an external agent</Btn>
				</div>
				<div data-testid="chat-privacy" style="font-size:var(--text-xs);color:var(--text-muted);line-height:1.5;overflow-wrap:anywhere">{privacyNote(provider)}</div>
			</div>
		{:else}
			<div
				data-testid="chat-empty"
				style="display:flex;flex-direction:column;align-items:center;gap:8px;padding:18px 16px;border-radius:var(--radius-md);border:var(--line-width) dashed var(--border-strong);background:var(--surface-inset);text-align:center"
			>
				<Icon n="sparkles" s={20} color="var(--agent-300)" />
				<div style="font-size:13px;color:var(--text-primary);font-weight:500">What should we do with this footage?</div>
				<div style="font-size:12px;color:var(--text-muted);line-height:1.5">{agentPurpose(settings.agentReview)}</div>
				<div style="display:flex;flex-wrap:wrap;justify-content:center;gap:6px">
					{#each EXAMPLE_PROMPTS as p (p)}
						<Btn size="sm" data-testid="chat-example" onclick={() => ask(p)}>{p}</Btn>
					{/each}
				</div>
			</div>
		{/if}
	{:else if items.length > 0}
		<div role="log" aria-label="Conversation with the assistant" aria-live="polite" aria-relevant="additions" style="display:flex;flex-direction:column;gap:8px">
			{#each items as item (item.id)}
				{#if item.kind === 'user'}
					<div
						data-testid="chat-user"
						data-selectable
						style="padding:7px 10px;border-radius:var(--radius-md);background:var(--surface-inset);border:var(--line-width) solid var(--border-subtle);font-size:13px;line-height:1.5;color:var(--text-primary);white-space:pre-wrap;overflow-wrap:anywhere"
					>{item.text}</div>
				{:else if item.kind === 'assistant'}
					<div
						data-testid="chat-assistant"
						data-selectable
						style="padding-left:10px;border-left:calc(var(--line-width) * 2) solid var(--agent-500);font-size:13px;line-height:1.55;color:var(--text-primary);white-space:pre-wrap;overflow-wrap:anywhere"
					>{item.text}</div>
				{:else if item.kind === 'tool'}
					{@render toolRow(item)}
				{:else}
					{const n = $derived(NOTICE[item.level])}
					<div
						role={item.level === 'error' ? 'alert' : 'status'}
						data-testid="chat-notice"
						data-level={item.level}
						style="display:flex;gap:7px;align-items:flex-start;padding:7px 9px;border-radius:var(--radius-sm);background:{n.fill};border:var(--line-width) solid var(--border-subtle);font-size:12px;line-height:1.5;color:var(--text-primary)"
					>
						<Icon n={n.n} s={13} color={n.color} style="margin-top:2px" />
						<span data-selectable style="flex:1;min-width:0;overflow-wrap:anywhere">{item.text}</span>
					</div>
				{/if}
			{/each}
			{#if waiting || chat.state.status}
				<div role="status" data-testid="chat-working" style="display:flex;align-items:center;gap:7px;font-size:12px;color:var(--text-muted)">
					<span class="kerf-spin" style="display:inline-flex;color:var(--agent-300)"><Icon n="loader" s={12} /></span>
					<span>{chat.state.status ?? 'Thinking…'}</span>
				</div>
			{/if}
		</div>
	{/if}
	<div bind:this={tail} aria-hidden="true" style="height:1px"></div>
</div>

<style>
	.tool {
		display: flex;
		align-items: center;
		gap: 7px;
		width: 100%;
		padding: 4px 6px;
		background: none;
		border: none;
		border-radius: var(--radius-sm);
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.tool:disabled {
		cursor: default;
	}
	.tool:not(:disabled):hover {
		background: var(--surface-hover);
	}
	.one-line {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.code {
		margin: 0;
		padding: 6px 8px;
		max-height: 140px;
		overflow: auto;
		background: var(--surface-inset);
		border: var(--line-width) solid var(--border-subtle);
		border-radius: var(--radius-sm);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		line-height: 1.45;
		color: var(--text-secondary);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
