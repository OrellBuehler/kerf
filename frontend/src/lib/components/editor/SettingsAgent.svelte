<script lang="ts">
	// Agent: Kerf's own assistant (whose model it runs on, and for each provider its model and API key), whether an AI
	// agent may connect (the embedded MCP server), where, with what token, and whether its edits wait for the user's
	// review. The MCP controls write through `setMcpSettings`; the listener restarts by itself when the address or the
	// switch moves, and what comes back is what is in force. An API key goes to the backend and no further: this page
	// learns only whether one is stored.
	import { onDestroy, untrack } from 'svelte';
	import SettingRow from './SettingRow.svelte';
	import McpConnect from './McpConnect.svelte';
	import Switch from './Switch.svelte';
	import ChoiceChips from './ChoiceChips.svelte';
	import Btn from './Btn.svelte';
	import Icon from './Icon.svelte';
	import AssistantModelList from './AssistantModelList.svelte';
	import { settings } from '#lib/settings.svelte';
	import { agentModels, agentStatus, clearAgentApiKey, confirmAction, mcpConnectionInfo, regenerateMcpToken, setAgentApiKey, setMcpSettings } from '#lib/api';
	import { chat } from '#lib/agent-chat.svelte';
	import { AddressField } from '#lib/agent-address.svelte';
	import { ModelList, NO_LIST, type ModelListState } from '#lib/agent-models';
	import { FORMATS, PROVIDERS, destinationLine, listStatus } from '#lib/agent-provider';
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
	import type { AgentFormat, AgentProvider, McpConnectionInfo, McpSettingsPatch } from '#lib/types';

	let info = $state<McpConnectionInfo | null>(null);
	let loadError = $state<string | null>(null);
	let lastSeen = $state<number | null>(null);
	let revealed = $state(false);
	let addr = $state('');
	let addrDirty = $state(false);
	let copied = $state(false);
	let busy = $state(false);

	// ---- Kerf's own assistant ---------------------------------------------------------------------------------------

	const uid = $props.id();
	const kind = $derived(settings.agentProvider);
	/** What the chat last read, while it is this provider's: nothing of another's is ever shown as this one's. */
	const current = $derived(chat.provider?.kind === kind ? chat.provider : null);
	const keySet = $derived(current !== null && chat.keySet);
	const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
	let gone = false;
	$effect(() => void chat.load());

	async function pickProvider(next: AgentProvider) {
		if (next === kind) return;
		try {
			await chat.reconfigure(() => settings.setAgentProvider(next));
		} catch (e) {
			toast.error("Couldn't change the assistant's provider", { description: reason(e) });
		}
	}

	// What was typed and is not saved is each provider's own, so switching loses nothing and mixes nothing.
	const each = <T,>(value: T): Record<AgentProvider, T> => ({ anthropic: value, openai: value, custom: value });
	let keyDrafts = $state(each(''));
	let keyErrors = $state(each<string | null>(null));
	let keyBusy = $state(each(false));
	let replacing = $state(each(false));
	let modelDrafts = $state(each<string | null>(null));
	let modelErrors = $state(each<string | null>(null));
	let formatError = $state<string | null>(null);

	// The address of a server of the user's own: saved on Enter or on leaving the field, never per keystroke.
	const address = new AddressField(
		() => settings.agentCustomUrl,
		async (url) => {
			const before = settings.agentCustomUrl;
			try {
				await chat.reconfigure(() => settings.setAgentCustomUrl(url));
			} catch (e) {
				if (gone) toast.error("Couldn't save the server address", { description: reason(e) });
				throw e;
			}
			if (settings.agentCustomUrl === before) return;
			forgetRefusals();
			replacing.custom = false;
		}
	);
	/** What was said of the custom server's other fields was said of an address that is being changed. */
	const forgetRefusals = () => (keyErrors.custom = modelErrors.custom = formatError = null);
	// Closing the page takes the reason with it: a press on the close button saves the address, is refused, and closes.
	onDestroy(() => {
		gone = true;
		if (address.error) toast.error("Couldn't save the server address", { description: address.error });
	});
	const ADDRESS_FIRST = 'Save the server address first.';
	const unsaved = $derived(kind === 'custom' && address.unsaved);
	/** A key, a model or a format of a server of the user's own waits for its address, and does not go without it. */
	const addressSettled = () => (kind === 'custom' ? address.settle() : Promise.resolve(true));
	/** On a button that waits for the address: leaving the field would save it, and the list that comes back can move the
	 *  button before the press ends. The click saves the address itself. */
	function holdAddressFocus(e: MouseEvent) {
		if (unsaved) e.preventDefault();
	}

	function onAddressKey(e: KeyboardEvent) {
		if (e.key === 'Enter') {
			e.preventDefault();
			void address.save();
		} else if (e.key === 'Escape' && address.draft !== null) {
			// Escape restores the saved address first, and closes the dialog only when there is nothing to restore.
			e.preventDefault();
			e.stopPropagation();
			address.restore();
			forgetRefusals();
		}
	}

	async function pickFormat(format: AgentFormat) {
		if (format === settings.agentCustomFormat) return;
		formatError = null;
		if (!(await addressSettled())) {
			formatError = ADDRESS_FIRST;
			return;
		}
		try {
			await settings.setAgentCustomFormat(format);
			await chat.reload();
		} catch (e) {
			formatError = reason(e);
		}
	}

	const KEY_LABELS: Record<AgentProvider, string> = {
		anthropic: 'Anthropic API key',
		openai: 'OpenAI API key',
		custom: 'API key (optional)'
	};
	const KEY_HINTS: Record<AgentProvider, string> = {
		anthropic: 'For the assistant on your Anthropic account. It is sent to Anthropic and nowhere else.',
		openai: 'For the assistant on your OpenAI account. It is sent to OpenAI and nowhere else.',
		custom: 'Only if your server asks for one. It is saved for this address and sent nowhere else.'
	};
	const KEY_PLACEHOLDERS: Record<AgentProvider, string> = { anthropic: 'sk-ant-…', openai: 'sk-…', custom: '' };
	const KEY_DETAIL =
		'The key is kept in a file in Kerf’s settings folder that only your user can read, not in the settings file, and is never shown again or given to an agent.';
	const KEY_DETAILS: Record<AgentProvider, string> = {
		anthropic: `${KEY_DETAIL} Without a key the assistant stays off; an agent you connect below works as before. Create a key in the Anthropic console.`,
		openai: `${KEY_DETAIL} Without a key the assistant stays off; an agent you connect below works as before. Create a key on OpenAI’s platform.`,
		custom: `${KEY_DETAIL} It belongs to the server’s address (scheme, host and port): at another address it is not sent, and back at this one it is again.`
	};

	async function saveKey() {
		const k = kind;
		const key = keyDrafts[k].trim();
		if (!key || keyBusy[k]) return;
		keyBusy[k] = true;
		keyErrors[k] = null;
		try {
			if (!(await addressSettled())) throw new Error(ADDRESS_FIRST);
			const url = k === 'custom' ? settings.agentCustomUrl : undefined;
			await settings.assistantQueue.run(() => setAgentApiKey(k, key, url));
			keyDrafts[k] = '';
			replacing[k] = false;
			await chat.reload();
			toast.success('Saved the API key');
			relist(k);
		} catch (e) {
			keyErrors[k] = reason(e);
		} finally {
			keyBusy[k] = false;
		}
	}

	async function removeKey() {
		const k = kind;
		const c = k === 'custom' ? CONFIRM.removeServerKey : CONFIRM.removeApiKey;
		if (!(await confirmAction(c.message, c.title, c))) return;
		keyBusy[k] = true;
		try {
			await settings.assistantQueue.run(() => clearAgentApiKey(k));
			replacing[k] = false;
			await chat.reload();
			toast.success('Removed the API key');
			relist(k);
		} catch (e) {
			toast.error("Couldn't remove the API key", { description: reason(e) });
		} finally {
			keyBusy[k] = false;
		}
	}

	const MODEL_HINTS: Record<AgentProvider, string> = {
		anthropic: 'Which model the assistant runs on. A larger one plans better and costs more per request; Anthropic bills your account directly.',
		openai: 'Which model the assistant runs on. A larger one plans better and costs more per request; OpenAI bills your account directly.',
		custom: 'The model the server is asked for; it has to support tool calls. Type an id, or pick one the server lists.'
	};
	const savedModel = $derived(
		kind === 'openai' ? settings.agentOpenaiModel : kind === 'custom' ? settings.agentCustomModel : settings.agentModel
	);
	const modelValue = $derived(modelDrafts[kind] ?? savedModel);
	const modelUnchanged = $derived(modelValue.trim() === savedModel);
	let modelList = $state<AssistantModelList | null>(null);

	async function saveModel(model: string) {
		const k = kind;
		modelErrors[k] = null;
		if (!(await addressSettled())) {
			modelErrors[k] = ADDRESS_FIRST;
			return;
		}
		try {
			await settings.setAgentModel(k, model);
			modelDrafts[k] = null;
			await chat.reload();
		} catch (e) {
			modelErrors[k] = reason(e);
		}
	}

	function applyModel() {
		const model = modelValue.trim();
		if (!model) return;
		if (model === savedModel) modelDrafts[kind] = null;
		else void saveModel(model);
	}

	function onModelKey(e: KeyboardEvent) {
		if (e.key === 'Enter') {
			e.preventDefault();
			applyModel();
		} else if (e.key === 'ArrowDown' && modelList) {
			e.preventDefault();
			modelList.focusList();
		} else if (e.key === 'Escape' && modelDrafts[kind] !== null) {
			e.preventDefault();
			e.stopPropagation();
			modelDrafts[kind] = null;
			modelErrors[kind] = null;
		}
	}

	// The list of the server's models: asked for when there is a custom server's address (and again when it, the format
	// or the key changes, or on Refresh), for OpenAI only when asked. Never while typing.
	let list = $state.raw<ModelListState>(NO_LIST);
	const listing = new ModelList(agentModels, (next) => (list = next), () => settings.assistantQueue.idle());
	let showAll = $state(false);
	const listFor = $derived(`${kind} ${settings.agentCustomUrl} ${settings.agentCustomFormat}`);
	$effect(() => {
		void listFor;
		untrack(() => {
			showAll = false;
			listing.reset();
			if (kind === 'custom' && settings.agentCustomUrl) void listing.load();
		});
	});

	function relist(k: AgentProvider) {
		if (k === kind && (k === 'custom' ? settings.agentCustomUrl !== '' : showAll)) void listing.load();
	}

	function showEvery() {
		showAll = true;
		void listing.load();
	}

	async function refreshList() {
		if (await addressSettled()) void listing.load();
	}

	const listLine = $derived(
		unsaved
			? 'Save the server address to see its models.'
			: kind === 'custom' && !settings.agentCustomUrl
				? 'Set the server address to see its models.'
				: listStatus({ kind, host: current?.host ?? '', ...list, models: list.models.length })
	);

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

{#snippet keyRow()}
	<SettingRow id="assistant-key" label={KEY_LABELS[kind]} stacked hint={KEY_HINTS[kind]} detail={KEY_DETAILS[kind]}>
		{#snippet now()}
			{#if !unsaved && keySet}
				<span data-testid="assistant-key-state" style="display:flex;align-items:center;gap:6px;color:var(--green-400)">
					<Icon n="circle-check" s={13} />
					{kind === 'custom' ? 'A key is saved for this address' : 'A key is saved'}
				</span>
			{:else}
				<span id="{uid}-key-state" data-testid="assistant-key-state" style="display:block;color:var(--text-muted)">
					{unsaved
						? 'Save the server address first: the key is saved for that address alone.'
						: kind === 'custom' && !settings.agentCustomUrl
							? 'Set the server address first: the key is saved for it.'
							: !current
								? '\u00a0'
								: kind === 'custom'
									? 'No key saved for this address'
									: 'No key saved'}
				</span>
			{/if}
		{/snippet}
		{#if keySet && !replacing[kind]}
			<div style="display:flex;gap:6px;align-items:center">
				<Btn size="sm" variant="secondary" icon="refresh-cw" iconSize={12} data-testid="assistant-key-replace" onclick={() => (replacing[kind] = true)}>Replace…</Btn>
				<Btn size="sm" variant="secondary" icon="trash" iconSize={12} disabled={keyBusy[kind]} data-testid="assistant-key-remove" onclick={removeKey}>Remove</Btn>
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
					value={keyDrafts[kind]}
					oninput={(e) => {
						keyDrafts[kind] = e.currentTarget.value;
						keyErrors[kind] = null;
					}}
					disabled={kind === 'custom' && !address.value.trim()}
					autocomplete="off"
					spellcheck="false"
					placeholder={KEY_PLACEHOLDERS[kind]}
					aria-label={KEY_LABELS[kind]}
					aria-invalid={keyErrors[kind] ? 'true' : undefined}
					aria-describedby={keyErrors[kind] ? `${uid}-key-error` : unsaved ? `${uid}-key-state` : undefined}
					data-testid="assistant-key-input"
					class="field"
				/>
				<Btn
					type="submit"
					variant="primary"
					size="sm"
					disabled={keyBusy[kind] || !keyDrafts[kind].trim()}
					aria-disabled={unsaved ? 'true' : undefined}
					onmousedown={holdAddressFocus}
					data-testid="assistant-key-save">Save key</Btn
				>
				{#if replacing[kind]}
					<Btn size="sm" variant="ghost" onclick={() => ((replacing[kind] = false), (keyDrafts[kind] = ''), (keyErrors[kind] = null))}>Cancel</Btn>
				{/if}
			</form>
			{#if keyErrors[kind]}
				<div id="{uid}-key-error" role="alert" data-testid="assistant-key-error" class="refused">{keyErrors[kind]}</div>
			{/if}
		{/if}
	</SettingRow>
{/snippet}

{#snippet modelRow()}
	<SettingRow
		id="assistant-model"
		label="Assistant model"
		stacked
		hint={MODEL_HINTS[kind]}
		detail={kind === 'custom' ? 'The list is the server’s own, asked for when the address is set and by Refresh. A model that takes no pictures is sent text only.' : undefined}
	>
		<div style="display:flex;flex-direction:column;gap:8px">
			{#if kind !== 'custom' && current && chat.models.length > 0}
				<ChoiceChips
					label="Assistant model"
					testid="assistant-model"
					value={savedModel}
					options={chat.models.map((m) => ({ value: m.id, label: m.label }))}
					onpick={(id: string) => void saveModel(id)}
				/>
			{/if}
			<div style="display:flex;gap:8px;align-items:center">
				<input
					type="text"
					value={modelValue}
					oninput={(e) => {
						modelDrafts[kind] = e.currentTarget.value;
						modelErrors[kind] = null;
					}}
					onkeydown={onModelKey}
					spellcheck="false"
					autocomplete="off"
					aria-label="Model id"
					aria-invalid={modelErrors[kind] ? 'true' : undefined}
					aria-describedby={modelErrors[kind] ? `${uid}-model-error` : kind === 'custom' ? `${uid}-models-status` : undefined}
					data-testid="assistant-model-id"
					class="field"
				/>
				<Btn
					variant="secondary"
					size="sm"
					disabled={modelUnchanged || !modelValue.trim()}
					aria-disabled={unsaved ? 'true' : undefined}
					data-testid="assistant-model-apply"
					onmousedown={holdAddressFocus}
					onclick={applyModel}>Apply</Btn
				>
			</div>
			{#if modelErrors[kind]}
				<div id="{uid}-model-error" role="alert" data-testid="assistant-model-error" class="refused">{modelErrors[kind]}</div>
			{/if}
			{#if kind === 'custom' || showAll}
				<div style="display:flex;align-items:flex-start;gap:8px">
					<span
						id="{uid}-models-status"
						role="status"
						data-testid="assistant-models-status"
						style="flex:1;min-width:0;padding-top:5px;font-size:12px;line-height:1.5;color:var(--text-muted);overflow-wrap:anywhere">{listLine}</span
					>
					<Btn
						variant="ghost"
						size="sm"
						icon="refresh-cw"
						iconSize={12}
						pending={list.loading}
						disabled={kind === 'custom' && !settings.agentCustomUrl && !unsaved}
						aria-disabled={unsaved ? 'true' : undefined}
						data-testid="assistant-models-refresh"
						onmousedown={holdAddressFocus}
						onclick={refreshList}>Refresh</Btn
					>
				</div>
				{#if !unsaved && !(kind === 'openai' && list.error)}
					<AssistantModelList
						bind:this={modelList}
						models={list.models}
						value={savedModel}
						query={modelDrafts[kind] ?? ''}
						id="{uid}-models"
						onpick={(id) => void saveModel(id)}
					/>
				{/if}
			{:else if kind === 'openai'}
				<div>
					<Btn variant="ghost" size="sm" data-testid="assistant-models-all" onclick={showEvery}>Show all models</Btn>
				</div>
			{/if}
		</div>
	</SettingRow>
{/snippet}

<SettingRow id="assistant-provider" label="Assistant provider" stacked>
	{#snippet hint()}
		Whose model Kerf’s own assistant runs on. Each provider keeps its own model and key.
	{/snippet}
	{#snippet detail()}
		A custom server is one you run or rent (Ollama, LM Studio, vLLM, OpenRouter) at an address you give; its key is
		optional. An agent you connect below is not affected by this choice.
	{/snippet}
	<ChoiceChips label="Assistant provider" testid="assistant-provider" value={kind} options={PROVIDERS} onpick={(p: AgentProvider) => void pickProvider(p)} />
	<div data-testid="assistant-destination" aria-live="polite" style="margin-top:8px;min-height:19px;font-size:12px;line-height:1.55;color:var(--text-secondary);overflow-wrap:anywhere">
		{current ? destinationLine(current) : ''}
	</div>
</SettingRow>

{#if kind === 'custom'}
	<SettingRow id="assistant-url" label="Server address" stacked>
		{#snippet hint()}
			The base URL of the server’s API. Plain http works only for this computer and your network.
		{/snippet}
		<input
			type="text"
			inputmode="url"
			value={address.value}
			oninput={(e) => {
				address.type(e.currentTarget.value);
				forgetRefusals();
			}}
			onkeydown={onAddressKey}
			onblur={() => void address.save()}
			spellcheck="false"
			autocomplete="off"
			placeholder="http://localhost:11434/v1"
			aria-label="Server address"
			aria-invalid={address.error ? 'true' : undefined}
			aria-describedby={address.error ? `${uid}-url-error` : undefined}
			data-testid="assistant-url"
			class="field"
			style="width:100%;box-sizing:border-box"
		/>
		{#if address.error}
			<div id="{uid}-url-error" role="alert" data-testid="assistant-url-error" class="refused">{address.error}</div>
		{/if}
	</SettingRow>

	<SettingRow id="assistant-format" label="Server format" stacked hint="The API the server speaks. Most servers speak the first one.">
		<ChoiceChips
			label="Server format"
			testid="assistant-format"
			describedby={formatError ? `${uid}-format-error` : undefined}
			value={settings.agentCustomFormat}
			options={FORMATS}
			onpick={(f: AgentFormat) => void pickFormat(f)}
		/>
		{#if formatError}
			<div id="{uid}-format-error" role="alert" data-testid="assistant-format-error" class="refused">{formatError}</div>
		{/if}
	</SettingRow>

	{@render modelRow()}
	{@render keyRow()}
{:else}
	<!-- Keyed, so no field carries what was typed (or its undo history) from one provider to the other. -->
	{#key kind}
		{@render keyRow()}
		{@render modelRow()}
	{/key}
{/if}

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

<style>
	.field {
		flex: 1;
		min-width: 0;
		height: 28px;
		padding: 0 8px;
		background: var(--surface-inset);
		color: var(--text-primary);
		border: var(--line-width) solid var(--border-default);
		border-radius: var(--radius-sm);
		font-family: var(--font-mono);
		font-size: 12px;
	}
	.field[aria-invalid='true'] {
		border-color: var(--red-400);
	}
	.field:disabled {
		color: var(--text-muted);
		border-color: var(--border-subtle);
	}
	.refused {
		margin-top: 6px;
		font-size: 12px;
		line-height: 1.5;
		color: var(--red-400);
		overflow-wrap: anywhere;
	}
</style>
