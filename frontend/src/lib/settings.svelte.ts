// App preferences (Svelte 5 runes).
//
// The settings that belong to the machine rather than to the cut: how much of
// the computer Kerf's media engine may take (`kerf_core::engine::cpu` enforces
// the budget), which analyses run on import, how the preview is made, how the
// workspace is arranged, what colors it is drawn in and which keys do what.
//
// The persisted values live on the Rust side (the platform config directory),
// so this holds only the resolved view and writes through `api.ts` — which
// keeps the browser harness working over localStorage.

import { clearRecentProjects, confirmAction, getSettings, recentProjects, resetSettings, setMcpSettings, setSettings } from './api';
import { toast } from './notifications.svelte';
import { ui } from './editor-ui.svelte';
import { mediaStatus } from './media-status.svelte';
import { timeDisplay } from './time-display.svelte';
import { CONFIRM } from './confirm-copy';
import { DEFAULT_EDITING, clampSeconds, parseEditing, type EditingPrefs } from './editing-prefs';
import { parseUserLooks, serializeUserLooks, type UserLook } from './user-looks';
import { gpuPreview } from './gpu-preview.svelte';
import { blockNotice, told } from './gpu-block';
import type { Theme } from './theme';
import { ThemeBookState } from './theme-book.svelte';
import { singleFlight } from './single-flight';
import { SerialQueue } from './serial-queue';
import {
	addBlocked,
	addWorkspace,
	checkName,
	defaultWorkspaces,
	describeAdopted,
	libraryTabFor,
	moveWorkspace,
	newWorkspaceKey,
	readWorkspaces,
	removeWorkspace,
	renameWorkspace,
	withLayout,
	withLibraryTab,
	withoutWorkspaces,
	WORKSPACE_IDS,
	type LibraryTab,
	type WorkspaceId,
	type WorkspaceKey,
	type WorkspacesState
} from './workspaces';
import {
	applyRebind,
	applyReset,
	detectPlatform,
	differsFromDefault,
	displayChord,
	emptyOverrides,
	hasOverrides,
	keyPreset,
	matchAction,
	modLabel,
	parseKeyOverrides,
	presetOf,
	presetOverrides,
	rebindConflicts,
	resetAll,
	resetPlan,
	resolveBindings,
	sameChord,
	serializeOverrides,
	setActionChords,
	type ActionDef,
	type ActionId,
	type Chord,
	type KeyEventLike,
	type KeyOverrides,
	type KeyPresetId,
	type Rebind,
	type ResetPlan,
	type Resolution
} from './keymap';
import type { AgentFormat, AgentProvider, AnalysisKind, AutoAnalysis, PreviewSource, ProxyEncoder, ProxySize, SettingsPatch, SettingsView, TimeDisplay } from './types';
import type { TipSpec } from './tip';

/** The named budgets. The slider still offers everything in between; these are
 *  the three answers people actually have to "how much of my computer?". */
export const CPU_PRESETS = [
	{
		id: 'background',
		label: 'Background',
		percent: 25,
		hint: 'Kerf keeps out of the way. Renders take longer; nothing else slows down.'
	},
	{
		id: 'balanced',
		label: 'Balanced',
		percent: 75,
		hint: 'Most of the machine for Kerf, enough left over to keep working beside it.'
	},
	{
		id: 'full',
		label: 'Full speed',
		percent: 100,
		hint: 'Every core, normal priority. Fastest renders — expect the rest of the system to crawl.'
	}
] as const;

/** The sections of the settings dialog (`settings-index.ts` lists them, in order). */
export type SettingsSection =
	| 'general'
	| 'appearance'
	| 'editing'
	| 'preview'
	| 'performance'
	| 'analysis'
	| 'agent'
	| 'keyboard'
	| 'advanced';

class SettingsStore {
	open = $state(false);
	/** The section the dialog opens on, when something other than the first was
	 *  asked for (Help › Keyboard shortcuts); the dialog takes it once. */
	wantSection = $state<SettingsSection | null>(null);
	/** The row of that section whose field takes focus, taken once too. */
	wantRow = $state<string | null>(null);
	loaded = $state(false);
	saving = $state(false);

	cpuPercent = $state(75);
	/** What the backend last confirmed. `cpuPercent` runs ahead of it while a
	 *  slider is being dragged, so "nothing changed" is judged against this. */
	private savedPercent = 75;
	/** Which analyses run by themselves when media is imported (a master and one per kind). */
	autoAnalysis = $state<AutoAnalysis>({
		enabled: true,
		silence: true,
		scenes: true,
		loudness: true,
		rhythm: true,
		transcript: true
	});
	/** How wide preview proxies are, pixels across (0 = none are made). */
	proxySize = $state<ProxySize>(1280);
	/** Which file the preview decodes. Export always reads the originals. */
	previewSource = $state<PreviewSource>('auto');
	/** What builds preview proxies: x264 on the cores, or the GPU end to end where a pipeline passed its check. */
	proxyEncoder = $state<ProxyEncoder>('software');
	/** Shade the delivery safe areas over the preview. Only visible while the
	 *  project is cut for a vertical or square frame; a 16:9 web export has no
	 *  chrome to stay clear of. */
	safeAreas = $state(false);
	/** Draw the Preview with the GPU compositor in a native surface where the plan
	 *  allows it (experimental; off by default). The JPEG path is the fallback for
	 *  every frame it does not draw and for every failure. */
	gpuPreview = $state(false);
	/** How times are written everywhere (`timeDisplay.mode` follows it). */
	timeMode = $state<TimeDisplay>('timecode');
	/** Open the project that was open last when Kerf starts with none named. */
	reopenLast = $state(false);
	/** Offer to tag the media an import brought in (Settings › Editing; the prompt's "Don't ask again" turns it off).
	 *  Off until asked for: a first import lands on the clip, and tags are offered where they are shown (the asset
	 *  Inspector's Tags section, the bin's menu). A stored choice, either way, is what the backend sends. */
	askTagsOnImport = $state(false);
	/** The `.kerf` files opened or saved most recently, newest first, the vanished ones dropped
	 *  (`refreshRecent`); File › Open Recent reads this. */
	recent = $state<string[]>([]);
	/** The editing defaults (Settings › Editing). `snap` is only the *start* state of the timeline's toggle. */
	editing = $state<EditingPrefs>({ ...DEFAULT_EDITING });
	private editingRead = false;
	/** Counts the settings changes that came from outside (an agent's `set_settings`): a page that holds its own
	 *  copy of something the backend owns (the Agent section) reads it again when this moves. */
	externalChanges = $state(0);
	/** Whether an agent's edits wait for the user's review. Written through `setMcpSettings` (the Agent
	 *  section), read back here so the panels can say when it is off. */
	agentReview = $state(true);
	/** The in-app assistant (Settings › Agent): whose model it is, each provider's own model (empty until the settings are
	 *  read) and, for a server of the user's own, its address and format. An API key is not a setting: the page only learns
	 *  whether one is stored (`chat.keySet`). */
	agentProvider = $state<AgentProvider>('anthropic');
	agentModel = $state('');
	agentOpenaiModel = $state('');
	agentCustomUrl = $state('');
	agentCustomFormat = $state<AgentFormat>('chat_completions');
	agentCustomModel = $state('');
	/** The assistant's writes (settings and keys), one at a time in the order asked for, so a key is never saved against
	 *  an address a queued write replaces. */
	readonly assistantQueue = new SerialQueue();
	cpuCores = $state(1);
	cpuThreads = $state(1);
	cpuMinPercent = $state(10);
	/** The workspaces — which is active, how each is arranged, the library
	 *  rail's tabs and collapsed state. Read once when the dock is built; from
	 *  then on this is the live copy (a view coming back from a write never
	 *  replaces it) and every change is written through, newest wins. Replaced,
	 *  never mutated, so the dockview JSON inside is not proxied. */
	workspaces = $state.raw<WorkspacesState>(defaultWorkspaces());
	private workspacesRead = false;
	/** Writes `workspaces` one at a time, reading it as each starts. */
	private writeWorkspaces = singleFlight(async () => {
		await this.write({ workspaces: this.workspaces }, 'workspace layout');
	});
	/** What the user changed about the keyboard — only that; an action they never
	 *  touched follows the defaults of whatever build is running. Like
	 *  `workspaces` it is read once and is the live copy from then on, every
	 *  change written through (newest wins), replaced and never mutated. */
	keyOverrides = $state.raw<KeyOverrides>(emptyOverrides());
	private keysRead = false;
	private writeKeys = singleFlight(async () => {
		await this.write({ keybindings: serializeOverrides(this.keyOverrides) }, 'keyboard shortcuts');
	});
	/** ⌘ and ⇧ are what a Mac writes; Ctrl and Shift are what everywhere else does. */
	readonly platform = detectPlatform();
	/** Every action's chords in force: the defaults with the user's changes on top. */
	bindings = $derived(resolveBindings(this.keyOverrides, this.platform));
	/** The user's themes and the editor (`theme-book.svelte.ts`). Read once from the settings; from then on this is the
	 *  live copy, written through one write at a time. */
	readonly themes = new ThemeBookState(async (blob) => {
		await this.write({ theme: blob }, 'theme');
	});
	private themesRead = false;
	/** The looks the user saved (`user-looks.ts`), the chips after the library's own. Read once, like `workspaces`; from then
	 *  on this is the live copy, every change written through (newest wins), replaced and never mutated. */
	looks = $state.raw<UserLook[]>([]);
	private looksRead = false;
	private writeLooks = singleFlight(async () => {
		await this.write({ looks: serializeUserLooks(this.looks) }, 'looks');
	});

	/** The preset the current percentage *is*, or null when it sits between them. */
	get cpuPreset() {
		return CPU_PRESETS.find((p) => p.percent === this.cpuPercent) ?? null;
	}

	/** The theme in force (the draft, while the editor is open). A new object whenever it changes, so what draws from
	 *  the page's tokens (the canvases) can depend on it. */
	get theme(): Theme {
		return this.themes.current;
	}

	private absorb(view: SettingsView) {
		this.cpuPercent = view.cpu_percent;
		this.savedPercent = view.cpu_percent;
		this.autoAnalysis = view.auto_analysis;
		this.proxySize = view.proxy_size;
		this.previewSource = view.preview_source;
		this.proxyEncoder = view.proxy_encoder ?? 'software';
		this.safeAreas = view.safe_areas;
		this.gpuPreview = view.gpu_preview ?? false;
		this.timeMode = view.time_display ?? 'timecode';
		timeDisplay.mode = this.timeMode;
		this.reopenLast = view.reopen_last_project ?? false;
		this.askTagsOnImport = view.ask_tags_on_import ?? false;
		this.agentReview = view.agent_review ?? true;
		// While more of the assistant's writes are queued, a view is older than what is on screen.
		if (!this.assistantQueue.busy) {
			this.agentProvider = view.agent_provider ?? 'anthropic';
			this.agentModel = view.agent_model ?? '';
			this.agentOpenaiModel = view.agent_openai_model ?? '';
			this.agentCustomUrl = view.agent_custom_url ?? '';
			this.agentCustomFormat = view.agent_custom_format ?? 'chat_completions';
			this.agentCustomModel = view.agent_custom_model ?? '';
		}
		this.editing = parseEditing(view.editing);
		if (!this.editingRead) {
			// The timeline starts with snapping as the preference says; what it is toggled to after that is the session's.
			ui.snap = this.editing.snap;
			this.editingRead = true;
		}
		if (this.gpuPreview && !gpuPreview.status) void gpuPreview.refresh();
		this.sayGpuBlock(view);
		this.cpuCores = view.cpu_cores;
		this.cpuThreads = view.cpu_threads;
		this.cpuMinPercent = view.cpu_min_percent;
		if (!this.workspacesRead) {
			const read = readWorkspaces(view.workspaces, view.layout);
			this.workspaces = read.state;
			this.workspacesRead = true;
			// Layouts brought up to date (stamped, a preset copy dropped, a new panel
			// cut in) are written back, so it happens once.
			if (read.changed) this.writeWorkspaces.request();
			const note = describeAdopted(read.adopted);
			if (note) toast.info(note.message, { description: note.description });
		}
		if (!this.keysRead) {
			this.keyOverrides = parseKeyOverrides(view.keybindings, this.platform);
			this.keysRead = true;
		}
		if (!this.themesRead) {
			this.themes.read(view.theme);
			this.themesRead = true;
		}
		if (!this.looksRead) {
			this.looks = parseUserLooks(view.looks);
			this.looksRead = true;
		}
		this.loaded = true;
	}

	/** The GPU preview turned itself off on this machine: say so once, quietly, and write that it was said (a
	 *  restart finds the block told and keeps quiet). The reason stays in Settings, with the preview's status. */
	private gpuBlockSaid = false;
	private sayGpuBlock(view: SettingsView) {
		const block = view.gpu_preview_block;
		// Another block, later in the session, is news again.
		if (!block) this.gpuBlockSaid = false;
		const note = blockNotice(block);
		if (!note || !block || this.gpuBlockSaid) return;
		this.gpuBlockSaid = true;
		toast.info(note.message, { description: note.description });
		void this.write({ gpu_preview_block: told(block) }, 'GPU preview note');
	}

	/** The settings changed behind our back (the `settings-changed` event, with the view in force): take them.
	 *  An event without the view reads them again. */
	noteChanged(view: SettingsView | null | undefined) {
		if (view && typeof view === 'object') this.absorb(view);
		else void this.load();
		this.externalChanges++;
		void ui.loadTranscriptionStatus();
		void mediaStatus.refresh();
	}

	async load() {
		try {
			this.absorb(await getSettings());
			void this.refreshRecent();
		} catch (e) {
			// Not worth a toast at launch: the dialog just shows the defaults.
			console.error('could not read settings', e);
		} finally {
			this.workspacesRead = true;
			this.keysRead = true;
			this.looksRead = true;
			this.loaded = true;
		}
	}

	private async write(patch: SettingsPatch, what: string): Promise<boolean> {
		this.saving = true;
		try {
			this.absorb(await setSettings(patch));
			return true;
		} catch (e) {
			toast.error(`Couldn't save the ${what}`, { description: String(e) });
			await this.load();
			return false;
		} finally {
			this.saving = false;
		}
	}

	/** Write the CPU budget through. The engine clamps, so the view that comes
	 *  back — not the value asked for — is what gets shown. */
	async setCpuPercent(percent: number) {
		const want = Math.round(percent);
		if (want === this.savedPercent) return;
		this.cpuPercent = want; // optimistic: the slider must not lag the drag
		await this.write({ cpu_percent: want }, 'CPU limit');
	}

	/** Change which analyses run by themselves on import: the master (`enabled`) or one kind. A
	 *  switch that touches transcription also refreshes what the transcript tab says about it. */
	async setAutoAnalysis(change: Partial<AutoAnalysis>) {
		const next = { ...this.autoAnalysis, ...change };
		if (JSON.stringify(next) === JSON.stringify(this.autoAnalysis)) return;
		this.autoAnalysis = next;
		if (await this.write({ auto_analysis: next }, 'analysis setting')) {
			await Promise.all([ui.loadTranscriptionStatus(), mediaStatus.refresh()]);
		}
	}

	/** Turn one kind of automatic analysis on or off. */
	setAutoKind(kind: AnalysisKind, on: boolean) {
		return this.setAutoAnalysis({ [kind]: on });
	}

	/** How wide preview proxies are. The backend queues the missing ones at the new size, and
	 *  the preview re-decodes from whichever file it should now. */
	async setProxySize(size: ProxySize) {
		if (size === this.proxySize) return;
		this.proxySize = size;
		await this.write({ proxy_size: size }, 'proxy size');
		await mediaStatus.refresh();
		ui.refreshPreview();
	}

	/** Build proxies on the GPU (or back on the cores). Proxies that exist are kept; the ones still to build follow. */
	async setProxyEncoder(encoder: ProxyEncoder) {
		if (encoder === this.proxyEncoder) return;
		this.proxyEncoder = encoder;
		await this.write({ proxy_encoder: encoder }, 'proxy encoder');
	}

	/** Which file the preview decodes (auto, always the original, only the proxy). */
	async setPreviewSource(source: PreviewSource) {
		if (source === this.previewSource) return;
		this.previewSource = source;
		await this.write({ preview_source: source }, 'preview source');
		await mediaStatus.refresh();
		ui.refreshPreview();
	}

	/** Show or hide the safe-area guides over the preview. */
	async setSafeAreas(on: boolean) {
		if (on === this.safeAreas) return;
		this.safeAreas = on;
		await this.write({ safe_areas: on }, 'safe-area setting');
	}

	/** Turn the GPU preview on or off. Off is immediate (the page stops asking at once); **on waits
	 *  for the write** — the page flips to asking the backend only when the backend has been told, or
	 *  its first request would find the setting still off and the pane would keep a JPEG until
	 *  something else nudged it. Then the frame under the playhead is asked for again. The backend
	 *  builds nothing until a frame wants it and frees everything when it goes off; the status is
	 *  re-read either way. */
	async setGpuPreview(on: boolean) {
		if (on === this.gpuPreview) return;
		if (!on) {
			this.gpuPreview = false;
			gpuPreview.clear();
		}
		await this.write({ gpu_preview: on }, 'GPU preview setting');
		await gpuPreview.refresh();
		ui.refreshPreview();
	}

	/** How times are written. Every readout follows at once (`timeDisplay.mode`); the write confirms it. */
	async setTimeMode(mode: TimeDisplay) {
		if (mode === this.timeMode) return;
		this.timeMode = mode;
		timeDisplay.mode = mode;
		await this.write({ time_display: mode }, 'time display setting');
	}

	async setReopenLast(on: boolean) {
		if (on === this.reopenLast) return;
		this.reopenLast = on;
		await this.write({ reopen_last_project: on }, 'launch setting');
	}

	async setAskTagsOnImport(on: boolean) {
		if (on === this.askTagsOnImport) return;
		this.askTagsOnImport = on;
		await this.write({ ask_tags_on_import: on }, 'import setting');
	}

	/** Re-read the recent projects: the ones whose file is gone are dropped (and forgotten by the backend). */
	async refreshRecent() {
		try {
			this.recent = await recentProjects();
		} catch {
			/* a list that cannot be read is an empty menu, not a toast */
		}
	}

	/** Forget the recent projects once the user has said so (File › Open Recent › Clear, Settings › General). */
	async clearRecentAsked() {
		const c = CONFIRM.clearRecent;
		if (await confirmAction(c.message, c.title, c)) await this.clearRecent();
	}

	async clearRecent() {
		try {
			await clearRecentProjects();
			this.recent = [];
		} catch (e) {
			toast.error("Couldn't clear the recent projects", { description: String(e) });
		}
	}

	/** Change the editing defaults and write them. `snap` also moves the timeline's toggle now, so what the
	 *  setting says is what the toolbar shows; the toggle itself stays a session choice. */
	async setEditing(change: Partial<EditingPrefs>) {
		const next: EditingPrefs = {
			snap: change.snap ?? this.editing.snap,
			still_seconds: clampSeconds(change.still_seconds ?? this.editing.still_seconds, DEFAULT_EDITING.still_seconds),
			title_seconds: clampSeconds(change.title_seconds ?? this.editing.title_seconds, DEFAULT_EDITING.title_seconds),
			park_playhead: change.park_playhead ?? this.editing.park_playhead
		};
		if (JSON.stringify(next) === JSON.stringify(this.editing)) return;
		this.editing = next;
		if (change.snap !== undefined) ui.snap = next.snap;
		await this.write({ editing: next }, 'editing defaults');
	}

	/** Replace the saved looks with `next` (built by `user-looks.ts`) and write them through. */
	setLooks(next: UserLook[]) {
		this.looks = next;
		this.writeLooks.request();
	}

	/** Write the assistant's settings. Unlike `write` a refusal is the caller's to show, in the backend's words, beside the
	 *  field it came from. */
	private async writeAssistant(patch: SettingsPatch): Promise<SettingsView> {
		try {
			const view = await this.assistantQueue.run(() => setSettings(patch));
			this.absorb(view);
			return view;
		} catch (e) {
			await this.load();
			throw e;
		}
	}

	setAgentProvider(kind: AgentProvider) {
		this.agentProvider = kind;
		return this.writeAssistant({ agent_provider: kind });
	}

	setAgentCustomFormat(format: AgentFormat) {
		this.agentCustomFormat = format;
		return this.writeAssistant({ agent_custom_format: format });
	}

	/** Not shown before it is saved: the backend refuses some addresses and tidies the others. Resolves to it as saved. */
	async setAgentCustomUrl(url: string): Promise<string> {
		const view = await this.writeAssistant({ agent_custom_url: url });
		// This write's own answer, taken even while a later write is queued (`absorb` leaves the field alone then).
		return (this.agentCustomUrl = view.agent_custom_url);
	}

	/** Choose the model of `kind`. An id the backend does not accept is refused, and the model in force is what is shown. */
	setAgentModel(kind: AgentProvider, model: string) {
		if (kind === 'openai') {
			this.agentOpenaiModel = model;
			return this.writeAssistant({ agent_openai_model: model });
		}
		if (kind === 'custom') {
			this.agentCustomModel = model;
			return this.writeAssistant({ agent_custom_model: model });
		}
		this.agentModel = model;
		return this.writeAssistant({ agent_model: model });
	}

	/** Hold an agent's edits for review (the default) or let them land directly. The write goes through the agent
	 *  switches (`setMcpSettings`), which the agent itself cannot reach; what comes back is what is in force. */
	async setAgentReview(on: boolean): Promise<boolean> {
		try {
			this.agentReview = (await setMcpSettings({ agent_review: on })).agent_review;
			return true;
		} catch (e) {
			toast.error("Couldn't change the review setting", { description: String(e) });
			return false;
		}
	}

	/** Put every preference back to its default (the backend keeps the old file beside the new one). What was
	 *  read once — workspaces, shortcuts, the theme, the timeline's starting snap — is read again from the
	 *  fresh view; the caller rebuilds the dock (`workspace.rebuild()`; this module cannot import it). */
	async resetAll(): Promise<boolean> {
		try {
			const view = await resetSettings();
			this.themes.forget();
			this.themesRead = false;
			this.workspacesRead = false;
			this.keysRead = false;
			this.editingRead = false;
			this.looksRead = false;
			this.absorb(view);
			await Promise.all([ui.loadTranscriptionStatus(), mediaStatus.refresh()]);
			ui.refreshPreview();
			return true;
		} catch (e) {
			toast.error("Couldn't reset the settings", { description: String(e) });
			return false;
		}
	}

	/** The tab the library shows in the active workspace. Each workspace keeps
	 *  its own, so picking Transcript while editing does not follow you to Color. */
	get libraryTab(): LibraryTab {
		return libraryTabFor(this.workspaces, this.workspaces.active);
	}

	get libraryCollapsed(): boolean {
		return this.workspaces.library.collapsed;
	}

	/** Change the live workspaces and write them through (see `singleFlight`: a
	 *  dock save, a rail click and a switch can overlap). */
	private changeWorkspaces(next: WorkspacesState) {
		this.workspaces = next;
		this.writeWorkspaces.request();
	}

	/** Make `id` the workspace the app opens on. */
	setActiveWorkspace(id: WorkspaceKey) {
		if (id === this.workspaces.active) return;
		this.changeWorkspaces({ ...this.workspaces, active: id });
	}

	/** Remember how `id` is arranged now. A built-in workspace's is recorded against the panels its preset opens in
	 *  this build (so a later build's new panel can be told from a closed one). */
	saveWorkspaceLayout(id: WorkspaceKey, layout: unknown) {
		this.changeWorkspaces(withLayout(this.workspaces, id, layout as NonNullable<WorkspacesState['layouts'][WorkspaceKey]>));
	}

	/** Forget how `id` was arranged and which library tab was picked in it, so it
	 *  is its preset again. The rail's fold is not a workspace's and stays. */
	resetWorkspace(id: WorkspaceId) {
		this.resetWorkspaces([id]);
	}

	/** The five built-in workspaces back to their presets; the ones the user saved are theirs and stay, and so does the
	 *  order of the buttons. */
	resetAllWorkspaces() {
		this.resetWorkspaces(WORKSPACE_IDS);
	}

	private resetWorkspaces(ids: readonly WorkspaceId[]) {
		const next = withoutWorkspaces(this.workspaces, ids);
		if (next !== this.workspaces) this.changeWorkspaces(next);
	}

	/** Keep `layout` as a workspace of its own called `name`, showing the library on `tab`; it is the one on show. Says
	 *  why not when the name is taken or empty or there is no room. */
	saveWorkspaceAs(name: string, layout: unknown, tab: LibraryTab): { ok: true; key: WorkspaceKey } | { ok: false; reason: string } {
		const blocked = addBlocked(this.workspaces);
		if (blocked) return { ok: false, reason: blocked };
		const checked = checkName(this.workspaces, name);
		if (!checked.ok) return checked;
		const key = newWorkspaceKey(this.workspaces);
		this.changeWorkspaces(addWorkspace(this.workspaces, key, checked.name, layout as NonNullable<WorkspacesState['layouts'][WorkspaceKey]>, tab));
		return { ok: true, key };
	}

	/** Call a saved workspace `name`. Says why not when the name is taken or empty. */
	renameWorkspace(key: WorkspaceKey, name: string): { ok: true; name: string } | { ok: false; reason: string } {
		const checked = checkName(this.workspaces, name, key);
		if (!checked.ok) return checked;
		const next = renameWorkspace(this.workspaces, key, checked.name);
		if (next !== this.workspaces) this.changeWorkspaces(next);
		return checked;
	}

	/** Delete a saved workspace (a built-in one is reset, not deleted). When it was on show the state names the one that
	 *  is now (`workspaces.active`), which the dock then builds (`workspace.remove`). */
	deleteWorkspace(key: WorkspaceKey) {
		const next = removeWorkspace(this.workspaces, key);
		if (next !== this.workspaces) this.changeWorkspaces(next);
	}

	/** Put a workspace's button at place `to` among them. */
	moveWorkspace(key: WorkspaceKey, to: number) {
		const next = moveWorkspace(this.workspaces, key, to);
		if (next !== this.workspaces) this.changeWorkspaces(next);
	}

	/** Pick the library's tab for the active workspace. */
	setLibraryTab(tab: LibraryTab) {
		if (tab === this.libraryTab) return;
		this.changeWorkspaces(withLibraryTab(this.workspaces, this.workspaces.active, tab));
	}

	setLibraryCollapsed(collapsed: boolean) {
		if (collapsed === this.workspaces.library.collapsed) return;
		this.changeWorkspaces({ ...this.workspaces, library: { ...this.workspaces.library, collapsed } });
	}

	// ---- keyboard ---------------------------------------------------------------

	/** The action a keypress runs, or null. */
	actionFor(e: KeyEventLike): ActionId | null {
		return matchAction(e, this.bindings) as ActionId | null;
	}

	/** What an action is bound to, as menus print it (`⌘Z`, `Ctrl+Z`), in order. */
	keysFor(id: ActionId | string): string[] {
		return (this.bindings[id] ?? []).map((c) => displayChord(c, this.platform));
	}

	/** The first chord, for a menu item or a tooltip — empty when unbound, so
	 *  the hint disappears with the key. */
	shortcut(id: ActionId): string {
		return this.keysFor(id)[0] ?? '';
	}

	/** A modifier's name in prose for this platform (`Option` on a Mac, `Alt` elsewhere). */
	modLabel(which: 'primary' | 'alt' | 'shift'): string {
		return modLabel(this.platform, which);
	}

	/** `Razor (C)`, or `Razor` when nothing is bound to it. */
	withShortcut(label: string, id: ActionId): string {
		const k = this.shortcut(id);
		return k ? `${label} (${k})` : label;
	}

	/** A tooltip for an action: its label, the key as keycaps (nothing when unbound) and a muted
	 *  second line for what the label cannot hold (`tip.ts`). */
	tip(label: string, id: ActionId, detail?: string): TipSpec {
		const keys = this.shortcut(id);
		return { text: label, ...(keys ? { keys } : {}), ...(detail ? { detail } : {}) };
	}

	/** The other actions that already use this chord where `rebind` would put it. */
	conflictsFor(rebind: Rebind): ActionDef[] {
		return rebindConflicts(this.bindings, rebind);
	}

	get hasKeyOverrides(): boolean {
		return hasOverrides(this.keyOverrides);
	}

	/** Whether an action has anything other than its defaults in force. Not the
	 *  same as having an override: another action's customisation can have taken
	 *  one of its default chords, and Reset has to stay on offer for that. */
	differsFromDefault(id: string): boolean {
		return differsFromDefault(this.bindings, id, this.platform);
	}

	/** Give an action a chord — in place of `rebind.replacing`, or beside its
	 *  others — settling any collision the way `resolution` says. With a collision
	 *  and no resolution nothing changes (the dialog asks first). */
	rebind(rebind: Rebind, resolution: Resolution | null = null) {
		this.changeKeys(applyRebind(this.keyOverrides, this.bindings, rebind, resolution, this.platform));
	}

	/** Take one chord off an action (it may end up unbound). */
	removeChord(id: string, chord: Chord) {
		const mine = (this.bindings[id] ?? []).filter((c) => !sameChord(c, chord));
		this.changeKeys(setActionChords(this.keyOverrides, id, mine, this.platform));
	}

	/** What putting an action back would run into: another action that has since
	 *  been given one of its default chords. */
	resetPlan(id: string): ResetPlan {
		return resetPlan(this.bindings, id, this.platform);
	}

	/** Put an action back to its defaults. With a collision (`resetPlan`) and no
	 *  resolution nothing changes. */
	resetKey(id: string, resolution: Resolution | null = null) {
		this.changeKeys(applyReset(this.keyOverrides, this.bindings, id, resolution, this.platform));
	}

	resetAllKeys() {
		this.changeKeys(resetAll(this.keyOverrides));
	}

	/** The keyboard preset in force, or null for one of the user's own. */
	get keyPreset(): KeyPresetId | null {
		return presetOf(this.keyOverrides, this.platform);
	}

	/** Put a preset's keyboard in place of whatever is stored (the dialog asks first when that is
	 *  something of the user's). */
	applyKeyPreset(id: KeyPresetId) {
		const preset = keyPreset(id);
		if (preset) this.changeKeys(presetOverrides(preset, this.platform));
	}

	private changeKeys(next: KeyOverrides) {
		if (next === this.keyOverrides) return;
		this.keyOverrides = next;
		this.writeKeys.request();
	}

	toggle() {
		this.open = !this.open;
		if (this.open && !this.loaded) void this.load();
	}

	/** Open the dialog on `section`. */
	openSection(section: SettingsSection, row: string | null = null) {
		this.wantSection = section;
		this.wantRow = row;
		if (!this.open) this.toggle();
	}

	close() {
		this.open = false;
	}
}

export const settings = new SettingsStore();
