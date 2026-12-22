<script lang="ts">
	// Agent: Kerf's own assistant (the user's Anthropic API key and which model it runs on), whether an AI agent may
	// connect (the embedded MCP server), where, with what token, and whether its edits wait for the user's review. The
	// MCP controls write through `setMcpSettings`; the listener restarts by itself when the address or the switch moves,
	// and what comes back is what is in force. The API key goes to the backend and no further: this page learns only
	// whether one is stored.
	import SettingRow from './SettingRow.svelte';
	import McpConnect from './McpConnect.svelte';
	import Switch from './Switch.svelte';
	import ChoiceChips from './ChoiceChips.svelte';
	import Btn from './Btn.svelte';
	import Icon from './Icon.svelte';
	import { settings } from '#lib/settings.svelte';
	import { agentStatus, clearAgentApiKey, confirmAction, mcpConnectionInfo, regenerateMcpToken, setAgentApiKey, setMcpSettings } from '#lib/api';
	import { chat } from '#lib/agent-chat.svelte';
	import { CONFIRM, type ConfirmCopy } from '#lib/confirm-copy';
	import { toast } from '#lib/notifications.svelte';
	import {
		addressNotice,
		addressProblem,
		awaitListener,
		envOverrideNote,
		lastSeenLine,
		mcpStatus,
		networkWarning,
		restartsListener,
		tokenDisplay
	} from '#lib/mcp-ui';
	import type { McpConnectionInfo, McpSettingsPatch } from '#lib/types';

	let info = $state<McpConnectionInfo | null>(null);
	let loadError = $state<string | null>(null);
	let lastSeen = $state<number | null>(null);
	let revealed = $state(false);
	let addr = $state('');
	let addrDirty = $state(false);
	let copied = $state(false);
	let busy = $state(false);

	// The assistant: whether a key is stored (the chat store knows), a key being typed, and the model.
	let keyDraft = $state('');
	let keyBusy = $state(false);
	let keyError = $state<string | null>(null);
	let replacing = $state(false);
	let modelDraft = $state('');
	let modelDirty = $state(false);
	$effect(() => void chat.load());
	$effect(() => {
		if (!modelDirty) modelDraft = settings.agentModel;
	});
	const modelUnchanged = $derived(modelDraft.trim() === settings.agentModel);

	async function saveKey() {
		const key = keyDraft.trim();
		if (!key || keyBusy) return;
		keyBusy = true;
		keyError = null;
		try {
			await setAgentApiKey('anthropic', key);
			keyDraft = '';
			replacing = false;
			await chat.load();
			toast.success('Saved the API key');
		} catch (e) {
			keyError = e instanceof Error ? e.message : String(e);
		} finally {
			keyBusy = false;
		}
	}

	async function removeKey() {
		const c = CONFIRM.removeApiKey;
		if (!(await confirmAction(c.message, c.title, c))) return;
		keyBusy = true;
		try {
			await clearAgentApiKey('anthropic');
			replacing = false;
			await chat.load();
			toast.success('Removed the API key');
		} catch (e) {
			toast.error("Couldn't remove the API key", { description: e instanceof Error ? e.message : String(e) });
		} finally {
			keyBusy = false;
		}
	}

	async function pickModel(id: string) {
		modelDirty = false;
		if (await settings.setAgentModel(id)) await chat.load();
	}

	async function applyModel() {
		if (modelUnchanged) return;
		await pickModel(modelDraft.trim());
	}

	async function load() {
		try {
			const next = await mcpConnectionInfo();
			info = next;
			loadError = null;
			if (!addrDirty) addr = next.configured_addr ?? '';
		} catch (e) {
			loadError = e instanceof Error ? e.message : String(e);
		}
		try {
			lastSeen = (await agentStatus()).last_seen_secs;
		} catch {
			/* the status line is a courtesy */
		}
	}

	// Read when the section shows, again every few seconds (the listener's state and the last request move
	// by themselves), and when a setting changed from outside (an agent's `set_settings`).
	$effect(() => {
		void settings.externalChanges;
		void load();
		const t = setInterval(() => void load(), 5000);
		return () => clearInterval(t);
	});

	/** Write one or more of the agent switches. What comes back replaces what is shown; a change that restarts the
	 *  listener is followed until it has (or has not) come up. Resolves to the state in force, or `null` when refused. */
	async function change(patch: McpSettingsPatch): Promise<McpConnectionInfo | null> {
		busy = true;
		try {
			let next = await setMcpSettings(patch);
			info = next;
			settings.agentReview = next.agent_review;
			if (!addrDirty) addr = next.configured_addr ?? '';
			if (restartsListener(patch)) {
				next = await awaitListener(mcpConnectionInfo, next);
				info = next;
			}
			return next;
		} catch (e) {
			toast.error("Couldn't change the agent setting", { description: e instanceof Error ? e.message : String(e) });
			await load();
			return null;
		} finally {
			busy = false;
		}
	}

	/** A switch was pressed: ask first when `ask` is given and it is being turned off, write it, and put the box back
	 *  to what is in force when the write was refused (the box moved on its own; the state it shows did not). */
	async function flip(
		box: HTMLInputElement,
		on: boolean,
		patch: McpSettingsPatch,
		inForce: () => boolean,
		ask?: ConfirmCopy
	) {
		if (!on && ask && !(await confirmAction(ask.message, ask.title, ask))) {
			box.checked = true;
			return;
		}
		if ((await change(patch)) === null) box.checked = inForce();
	}

	const problem = $derived(info ? addressProblem(addr, info.require_token) : null);
	const unchanged = $derived(info ? addr.trim() === (info.configured_addr ?? '') : true);

	async function applyAddr() {
		if (problem || unchanged) return;
		const wanted = addr.trim();
		addrDirty = false;
		const asked = wanted === '' ? null : wanted;
		const done = await change({ mcp_addr: asked });
		if (!done) return;
		const note = addressNotice(done, asked);
		toast[note.tone](note.title, note.description ? { description: note.description } : undefined);
	}

	async function copyToken() {
		if (!info?.token) return;
		try {
			await navigator.clipboard.writeText(info.token);
			copied = true;
			setTimeout(() => (copied = false), 1400);
		} catch {
			toast.error("Couldn't copy — show the token and copy it manually");
		}
	}

	async function newToken() {
		const c = CONFIRM.newToken;
		if (!(await confirmAction(c.message, c.title, c))) return;
		busy = true;
		try {
			await regenerateMcpToken();
			await load();
			toast.success('Made a new access token', { description: 'Give it to every agent that connects.' });
		} catch (e) {
			toast.error("Couldn't make a new token", { description: e instanceof Error ? e.message : String(e) });
		} finally {
			busy = false;
		}
	}

	const status = $derived(info ? mcpStatus(info) : null);
	const TONE: Record<string, string> = {
		ok: 'var(--green-400)',
		warn: 'var(--orange-400)',
		danger: 'var(--red-400)',
		off: 'var(--text-muted)'
	};
	const override = $derived(info ? envOverrideNote(info) : null);
	const network = $derived(info ? networkWarning(info.configured_addr, info.require_token) : null);
</script>

<SettingRow id="assistant-key" label="Anthropic API key" stacked>
	{#snippet hint()}
		Kerf’s own assistant runs on your Anthropic account. Frames and transcripts of your footage are sent to Anthropic while it works.
	{/snippet}
	{#snippet detail()}
		The key is kept in a file in Kerf’s settings folder that only your user can read, not in the settings file, and is never
		shown again or given to an agent. Without a key the assistant stays off; an agent you connect below works as before.
		Create a key in the Anthropic console.
	{/snippet}
	{#snippet now()}
		{#if chat.keySet}
			<span data-testid="assistant-key-state" style="display:flex;align-items:center;gap:6px;color:var(--green-400)">
				<Icon n="circle-check" s={13} />
				A key is saved
			</span>
		{:else}
			<span data-testid="assistant-key-state" style="display:block;color:var(--text-muted)">No key saved</span>
		{/if}
	{/snippet}
	{#if chat.keySet && !replacing}
		<div style="display:flex;gap:6px;align-items:center">
			<Btn size="sm" variant="secondary" icon="refresh-cw" iconSize={12} data-testid="assistant-key-replace" onclick={() => (replacing = true)}>Replace…</Btn>
			<Btn size="sm" variant="secondary" icon="trash" iconSize={12} disabled={keyBusy} data-testid="assistant-key-remove" onclick={removeKey}>Remove</Btn>
		</div>
	{:else}
		<form
			style="display:flex;gap:8px;align-items:center"
			onsubmit={(e) => {
				e.preventDefault();
				void saveKey();
			}}
		>
			<input
				type="password"
				bind:value={keyDraft}
				autocomplete="off"
				spellcheck="false"
				placeholder="sk-ant-…"
				aria-label="Anthropic API key"
				aria-invalid={keyError ? 'true' : undefined}
				data-testid="assistant-key-input"
				style="flex:1;min-width:0;height:28px;padding:0 8px;background:var(--surface-inset);color:var(--text-primary);border:var(--line-width) solid {keyError
					? 'var(--red-400)'
					: 'var(--border-default)'};border-radius:var(--radius-sm);font-family:var(--font-mono);font-size:12px"
			/>
			<Btn type="submit" variant="primary" size="sm" disabled={keyBusy || !keyDraft.trim()} data-testid="assistant-key-save">Save key</Btn>
			{#if replacing}
				<Btn size="sm" variant="ghost" onclick={() => ((replacing = false), (keyDraft = ''), (keyError = null))}>Cancel</Btn>
			{/if}
		</form>
		{#if keyError}
			<div role="alert" data-testid="assistant-key-error" style="margin-top:6px;font-size:12px;color:var(--red-400)">{keyError}</div>
		{/if}
	{/if}
</SettingRow>

<SettingRow id="assistant-model" label="Assistant model" stacked>
	{#snippet hint()}
		Which model the assistant runs on. A larger one plans better and costs more per request; Anthropic bills your account directly.
	{/snippet}
	<div style="display:flex;flex-direction:column;gap:8px">
		{#if chat.models.length > 0}
			<ChoiceChips
				label="Assistant model"
				testid="assistant-model"
				value={settings.agentModel}
				options={chat.models.map((m) => ({ value: m.id, label: m.label }))}
				onpick={(id: string) => void pickModel(id)}
			/>
		{/if}
		<div style="display:flex;gap:8px;align-items:center">
			<input
				type="text"
				bind:value={modelDraft}
				oninput={() => (modelDirty = true)}
				onkeydown={(e) => e.key === 'Enter' && void applyModel()}
				spellcheck="false"
				aria-label="Model id"
				data-testid="assistant-model-id"
				style="flex:1;min-width:0;height:28px;padding:0 8px;background:var(--surface-inset);color:var(--text-primary);border:var(--line-width) solid var(--border-default);border-radius:var(--radius-sm);font-family:var(--font-mono);font-size:12px"
			/>
			<Btn variant="secondary" size="sm" disabled={modelUnchanged || !modelDraft.trim()} data-testid="assistant-model-apply" onclick={applyModel}>Apply</Btn>
		</div>
	</div>
</SettingRow>

<SettingRow id="agent-review" for="sw-agent-review" label="Review the agent’s edits before they land">
	{#snippet hint()}
		On, everything an agent changes waits as a proposal you look at on the timeline and apply, pick from or discard. Off,
		its edits land as they are made, each one a step you can undo.
	{/snippet}
	{#snippet detail()}
		A task an agent works on is included either way: with review off its work lands too, and the finished task shows as
		applied. A proposal that is already waiting stays until you apply or discard it.
	{/snippet}
	<Switch
		id="sw-agent-review"
		label="Review the agent’s edits before they land"
		testid="agent-review"
		checked={settings.agentReview}
		disabled={busy}
		onchange={(on, box) => void flip(box, on, { agent_review: on }, () => settings.agentReview, CONFIRM.agentReviewOff)}
	/>
</SettingRow>

<SettingRow id="mcp-enabled" for="sw-mcp-enabled" label="Let agents connect">
	{#snippet hint()}
		Kerf runs an MCP server on this computer so an AI agent — Claude Code, Cursor and others — can look at your project
		and edit it.
	{/snippet}
	{#snippet detail()}
		It edits through the same engine the buttons use. Nothing leaves your machine unless you point the server at a network
		address.
	{/snippet}
	{#snippet now()}
		{#if loadError}
			<span style="display:block;color:var(--red-400)">Couldn't read the server's state: {loadError}</span>
		{:else if status && info}
			<span data-testid="mcp-status" data-tone={status.tone} style="display:flex;align-items:center;gap:6px;color:{TONE[status.tone]}">
				<Icon n={status.tone === 'ok' ? 'circle-check' : status.tone === 'danger' ? 'circle-alert' : 'plug'} s={13} />
				{status.text}
			</span>
			{#if info.enabled && info.running}
				<span style="display:block;margin-top:3px;color:var(--text-muted)">{lastSeenLine(lastSeen)}</span>
			{/if}
		{/if}
	{/snippet}
	{#if info}
		<Switch
			id="sw-mcp-enabled"
			label="Let agents connect"
			testid="mcp-enabled"
			checked={info.enabled}
			disabled={busy}
			onchange={(on, box) => void flip(box, on, { mcp_enabled: on }, () => info?.enabled ?? !on, CONFIRM.serverOff)}
		/>
	{/if}
</SettingRow>

<SettingRow id="mcp-address" label="Address" stacked>
	{#snippet hint()}
		Where the server listens, as host:port. Empty is the default, 127.0.0.1:7777 — reachable from this computer only. The
		server restarts by itself when this changes.
	{/snippet}
	{#if info}
		<div style="display:flex;gap:8px;align-items:center">
			<input
				type="text"
				bind:value={addr}
				oninput={() => (addrDirty = true)}
				onkeydown={(e) => e.key === 'Enter' && void applyAddr()}
				placeholder="127.0.0.1:7777"
				aria-label="Server address"
				aria-invalid={problem ? 'true' : undefined}
				data-testid="mcp-address"
				spellcheck="false"
				style="flex:1;min-width:0;height:28px;padding:0 8px;background:var(--surface-inset);color:var(--text-primary);border:var(--line-width) solid {problem
					? 'var(--red-400)'
					: 'var(--border-default)'};border-radius:var(--radius-sm);font-family:var(--font-mono);font-size:12px"
			/>
			<Btn variant="secondary" size="sm" disabled={busy || unchanged || !!problem} data-testid="mcp-address-apply" onclick={applyAddr}>Apply</Btn>
		</div>
		{#if problem}
			<div role="alert" style="margin-top:6px;font-size:12px;color:var(--red-400)">{problem}</div>
		{/if}
		{#if override}
			<div data-testid="mcp-env-note" style="margin-top:8px;display:flex;gap:6px;font-size:12px;line-height:1.5;color:var(--orange-400)">
				<Icon n="info" s={13} style="flex:none;margin-top:2px" />
				<span>{override}</span>
			</div>
		{/if}
		{#if network}
			<div style="margin-top:6px;font-size:12px;line-height:1.5;color:var(--text-muted)">{network}</div>
		{/if}
	{/if}
</SettingRow>

<SettingRow id="mcp-token" label="Access token" stacked>
	{#snippet hint()}
		With the token required, an agent has to send it with every request — another program on this computer cannot
		drive Kerf without it. Turn it off only on a machine nobody else uses.
	{/snippet}
	{#if info}
		<div style="margin-bottom:4px">
			<Switch
				label="Require the access token"
				text="Require the access token"
				testid="mcp-require-token"
				checked={info.require_token}
				disabled={busy}
				onchange={(on, box) => void flip(box, on, { mcp_require_token: on }, () => info?.require_token ?? !on, CONFIRM.tokenOff)}
			/>
		</div>
		{#if info.token_problem}
			<div role="alert" data-testid="mcp-token-problem" style="margin-bottom:8px;display:flex;gap:6px;font-size:12px;line-height:1.5;color:var(--orange-400)">
				<Icon n="alert-triangle" s={13} style="flex:none;margin-top:2px" />
				<span>{info.token_problem}</span>
			</div>
		{/if}
		<div style="display:flex;gap:6px;align-items:center">
			<code
				data-selectable
				data-testid="mcp-token-value"
				style="flex:1;min-width:0;padding:6px 8px;border-radius:var(--radius-sm);background:var(--surface-inset);border:var(--line-width) solid var(--border-subtle);font-family:var(--font-mono);font-size:12px;color:var(--text-secondary);overflow:hidden;text-overflow:ellipsis;white-space:nowrap"
				>{tokenDisplay(info.token, revealed)}</code
			>
			<Btn size="sm" variant="secondary" icon={revealed ? 'eye-off' : 'eye'} iconSize={12} aria-pressed={revealed} onclick={() => (revealed = !revealed)}
				>{revealed ? 'Hide' : 'Show'}</Btn
			>
			<Btn size="sm" variant="secondary" icon={copied ? 'check' : 'copy'} iconSize={12} disabled={!info.token} data-testid="mcp-token-copy" onclick={copyToken}
				>{copied ? 'Copied' : 'Copy'}</Btn
			>
			<Btn size="sm" variant="secondary" icon="refresh-cw" iconSize={12} disabled={busy} data-testid="mcp-token-new" onclick={newToken}>New token…</Btn>
		</div>
	{/if}
</SettingRow>

<SettingRow id="mcp-connect" label="Connect an agent" stacked>
	{#snippet hint()}
		Paste one of these into your agent’s setup. The agent edits the project you have open{settings.agentReview
			? ' and proposes changes you review'
			: ' — review is off, so its edits land directly'}.
	{/snippet}
	{#if info}
		{#if info.enabled}
			<McpConnect {info} bind:revealed />
		{:else}
			<div style="font-size:12px;color:var(--text-muted)">Agents cannot connect while the server is off.</div>
		{/if}
	{/if}
</SettingRow>
