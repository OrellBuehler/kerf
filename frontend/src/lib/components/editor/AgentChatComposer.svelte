<script lang="ts">
	// What you say to the assistant: Enter sends, Shift+Enter is a new line, and while it works the send button is Stop. It
	// is off while the provider still needs something filled in (`chat.provider.missing`), and the line under it says
	// where footage goes and which model answers: while a run is going, the run's, whatever the settings say by then. A
	// short panel drops that line for Anthropic only: the status line cuts off before another provider's host. Enter in a
	// text field is the field's own key, not a shortcut (`keymap.test.ts` lists it with the task field's).
	import Icon from './Icon.svelte';
	import IconBtn from './IconBtn.svelte';
	import { chat } from '#lib/agent-chat.svelte';
	import { showComposerHint } from '#lib/agent-status';
	import { composerNote, missingCopy, modelAt } from '#lib/agent-provider';
	import { settings } from '#lib/settings.svelte';

	let { panelHeight = 0 }: { panelHeight?: number } = $props();

	let field = $state<HTMLTextAreaElement | null>(null);
	/** What the settings still miss, said once no run is going. */
	const setup = $derived(!chat.running && chat.provider?.missing ? missingCopy(chat.provider.missing, chat.provider) : null);
	const to = $derived(chat.destination);
	const hintShown = $derived(showComposerHint(panelHeight));
	const hostLine = $derived(!hintShown && to !== null && to.provider.kind !== 'anthropic');

	/** Grow with the text, up to five lines. A panel that is not showing (its dock tab is behind another) measures 0: the
	 *  field then keeps its one line until the next change of the text. */
	function fit() {
		if (!field) return;
		field.style.height = 'auto';
		const wanted = field.scrollHeight;
		field.style.height = wanted > 0 ? `${Math.min(wanted, 110)}px` : '';
	}
	$effect(() => {
		void chat.draft;
		fit();
	});

	async function send() {
		if (!chat.canSend) return;
		await chat.send();
		field?.focus();
	}

	function onKey(e: KeyboardEvent) {
		if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
			e.preventDefault();
			void send();
		}
	}
</script>

<div style="flex:none;padding:6px var(--panel-pad);border-top:var(--line-width) solid var(--border-default);background:var(--surface-app);display:flex;flex-direction:column;gap:6px">
	{#if chat.error}
		<div role="alert" data-testid="chat-error" style="display:flex;gap:7px;align-items:flex-start;font-size:12px;line-height:1.45;color:var(--red-400)">
			<Icon n="circle-alert" s={13} style="margin-top:2px" />
			<span style="flex:1;min-width:0;overflow-wrap:anywhere">{chat.error}</span>
		</div>
	{/if}
	<div
		class="k-field"
		style="display:flex;align-items:flex-end;gap:8px;min-height:32px;padding:3px 4px 3px 10px;background:var(--surface-inset);border:var(--line-width) solid var(--input);border-radius:var(--radius-sm);opacity:{setup ? 0.5 : 1}"
	>
		<Icon n="sparkles" s={14} color="var(--text-muted)" style="margin-bottom:8px" />
		<textarea
			bind:this={field}
			bind:value={chat.draft}
			onkeydown={onKey}
			rows="1"
			disabled={setup !== null}
			data-testid="chat-input"
			aria-label="Message for the assistant"
			aria-describedby="agent-chat-hint"
			placeholder={setup ? setup.placeholder : 'Ask the assistant to edit…'}
			style="flex:1;min-width:0;min-height:28px;resize:none;background:none;border:none;outline:none;padding:5px 0;color:var(--text-primary);font-family:var(--font-sans);font-size:13px;line-height:1.4"
		></textarea>
		{#if chat.running}
			<IconBtn title="Stop the assistant" size={26} data-testid="chat-stop" onclick={() => void chat.stop()} style="color:var(--red-400)">
				<Icon n="circle-stop" s={15} />
			</IconBtn>
		{:else}
			<IconBtn
				title="Send"
				size={26}
				data-testid="chat-send"
				disabled={!chat.canSend}
				onclick={() => void send()}
				style="color:{chat.canSend ? 'var(--kerf-300)' : ''}"
			>
				<Icon n="arrow-up" s={15} />
			</IconBtn>
		{/if}
	</div>
	<span
		id="agent-chat-hint"
		data-testid="chat-hint"
		class={hintShown || setup || hostLine ? '' : 'sr-only'}
		style={hintShown || setup || hostLine ? 'font-size:12px;color:var(--text-muted);line-height:1.4;overflow-wrap:anywhere' : undefined}
	>
		{#if setup}
			{setup.hint}
			<button type="button" class="to-settings" data-testid="chat-hint-setup" onclick={() => settings.openSection('agent', setup.row)}>Settings › Agent</button>.
		{:else if to?.provider.host && hostLine}
			<span class="sr-only">{composerNote(to.provider)}</span>
			{modelAt(to.model, to.provider)}
		{:else if to?.provider.host}
			{composerNote(to.provider)}{#if to.model && hintShown}{' '}<span>Model: {to.model}.</span>{/if}
		{/if}
	</span>
</div>

<style>
	.to-settings {
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		color: var(--kerf-300);
		text-decoration: underline;
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	.to-settings:focus-visible {
		outline: var(--focus-outline);
		outline-offset: 1px;
	}
</style>
