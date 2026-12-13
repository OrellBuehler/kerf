<script lang="ts">
	// What you say to the assistant: Enter sends, Shift+Enter is a new line, and while it works the send button is Stop. The
	// key is never here — only whether one is stored (`chat.keySet`). Enter in a text field is the field's own key, not a
	// shortcut (`keymap.test.ts` lists it with the task field's).
	import Icon from './Icon.svelte';
	import IconBtn from './IconBtn.svelte';
	import { chat } from '#lib/agent-chat.svelte';
	import { showComposerHint } from '#lib/agent-status';

	let { panelHeight = 0 }: { panelHeight?: number } = $props();

	let field = $state<HTMLTextAreaElement | null>(null);
	const noKey = $derived(chat.loaded && !chat.keySet);
	const hint = $derived(
		noKey
			? 'Add an API key in Settings › Agent to talk to the assistant here.'
			: 'Frames and transcripts of your footage are sent to Anthropic while it works.'
	);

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
		style="display:flex;align-items:flex-end;gap:8px;min-height:32px;padding:3px 4px 3px 10px;background:var(--surface-inset);border:var(--line-width) solid var(--input);border-radius:var(--radius-sm);opacity:{noKey ? 0.5 : 1}"
	>
		<Icon n="sparkles" s={14} color="var(--text-muted)" style="margin-bottom:8px" />
		<textarea
			bind:this={field}
			bind:value={chat.draft}
			onkeydown={onKey}
			rows="1"
			disabled={noKey}
			data-testid="chat-input"
			aria-label="Message for the assistant"
			aria-describedby="agent-chat-hint"
			placeholder={noKey ? 'Add an API key to start' : 'Ask the assistant to edit…'}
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
		class={showComposerHint(panelHeight) || noKey ? '' : 'sr-only'}
		style={showComposerHint(panelHeight) || noKey ? 'font-size:12px;color:var(--text-muted);line-height:1.4' : undefined}
	>
		{hint}{#if !noKey && chat.model && showComposerHint(panelHeight)}<span> Model: {chat.model}.</span>{/if}
	</span>
</div>
