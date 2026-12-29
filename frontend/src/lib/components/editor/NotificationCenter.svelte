<script lang="ts">
	import { fromAction } from 'svelte/attachments';
	import Icon from './Icon.svelte';
	import EmptyState from './EmptyState.svelte';
	import Btn from './Btn.svelte';
	import Chip from './Chip.svelte';
	import { windows } from '#lib/windows.svelte';
	import { documentOf } from '#lib/realm';
	import { notifications, toast, type Notice } from '#lib/notifications.svelte';
	import { revealPath } from '#lib/api';
	import { failure } from '#lib/failure-copy';
	import { STATUS_LOOK as look } from '#lib/status-look';
	import { tip } from '#lib/tip';

	let el = $state<HTMLDivElement | null>(null);
	let filter = $state<'all' | 'unread' | 'errors'>('all');

	// Ages are shown relative, so they have to keep moving while the panel is up.
	let now = $state(Date.now());
	$effect(() => {
		if (!notifications.open) return;
		now = Date.now();
		const t = setInterval(() => (now = Date.now()), 15_000);
		return () => clearInterval(t);
	});

	const shown = $derived(
		notifications.items.filter((n) =>
			filter === 'unread' ? !n.read : filter === 'errors' ? n.kind === 'error' || n.kind === 'warning' : true
		)
	);

	function age(n: Notice): string {
		const s = Math.max(0, Math.round((now - n.at) / 1000));
		if (s < 60) return 'just now';
		if (s < 3600) return `${Math.floor(s / 60)}m ago`;
		if (s < 86_400) return `${Math.floor(s / 3600)}h ago`;
		return new Date(n.at).toLocaleDateString();
	}

	const clock = (n: Notice) => new Date(n.at).toLocaleTimeString();

	// A notice about a file keeps its path, so the folder can be shown from here an hour later; the folder, not the
	// file, opens (`reveal_path`), so it works for a file that has since been moved or deleted.
	const reveal = (path: string) => void revealPath(path).catch((e) => toast.error(failure("Couldn't show the file in its folder", e)));

	// The panel takes focus when it opens, so the keys start inside it, and Escape gives it back to
	// the bell that opened it.
	$effect(() => {
		if (notifications.open && el) el.focus({ preventScroll: true });
	});

	function onEscape(e: KeyboardEvent) {
		if (notifications.open && e.key === 'Escape') {
			e.preventDefault();
			notifications.open = false;
			documentOf(el).querySelector<HTMLElement>('[data-notification-bell]')?.focus({ preventScroll: true });
		}
	}

	$effect(() => {
		const stops = [windows.listen('pointerdown', onWindowPointerDown), windows.listen('keydown', onEscape)];
		return () => stops.forEach((stop) => stop());
	});

	function onWindowPointerDown(e: PointerEvent) {
		if (!notifications.open) return;
		if (e.target instanceof Node) {
			if (el?.contains(e.target)) return;
			// The bell toggles the panel itself; closing here too would reopen it.
			if ((e.target as HTMLElement).closest?.('[data-notification-bell]')) return;
		}
		notifications.open = false;
	}
</script>

<!-- A press outside the panel, or Escape, closes it — in whichever window it happens: a
     detached panel's window never reaches a listener on the editor's. -->
{#if notifications.open}
	<div
		bind:this={el}
		role="dialog"
		aria-label="Notifications"
		tabindex="-1"
		style="position:fixed;top:calc(var(--titlebar-h) + 4px);right:10px;z-index:70;width:380px;max-width:calc(100vw - 20px);max-height:min(60vh,520px);display:flex;flex-direction:column;background:var(--surface-panel);border:var(--line-width) solid var(--border-strong);border-radius:var(--radius-md);box-shadow:var(--shadow-lg);overflow:hidden;font-family:var(--font-sans)"
	>
		<div
			style="flex:none;display:flex;align-items:center;gap:8px;padding:9px 10px 9px 12px;border-bottom:var(--line-width) solid var(--border-default)"
		>
			<Icon n="bell" s={14} color="var(--text-secondary)" />
			<span style="font:var(--type-ui);font-weight:600;color:var(--text-primary)">Notifications</span>
			{#if notifications.unread}
				<span style="font-family:var(--font-mono);font-size:var(--text-2xs);color:var(--text-muted)"
					>{notifications.unread} unread</span
				>
			{/if}
			<div style="flex:1"></div>
			<Btn
				size="sm"
				disabled={notifications.unread === 0}
				title="Mark every notification as read"
				onclick={() => notifications.markAllRead()}>Mark all read</Btn
			>
			<Btn
				size="sm"
				disabled={notifications.items.length === 0}
				title="Clear the log"
				onclick={() => notifications.clear()}>Clear</Btn
			>
		</div>

		<div role="group" aria-label="Show" style="flex:none;display:flex;gap:5px;padding:8px 12px;border-bottom:var(--line-width) solid var(--border-subtle)">
			{#each [['all', 'All'], ['unread', 'Unread'], ['errors', 'Problems']] as const as [k, label] (k)}
				<Chip pressed={filter === k} onclick={() => (filter = k)}>{label}</Chip>
			{/each}
		</div>

		<div style="flex:1;overflow-y:auto;min-height:0">
			{#if shown.length === 0}
				<EmptyState
					icon="bell"
					pad={34}
					title={notifications.items.length === 0
						? 'Nothing has been reported yet.'
						: filter === 'unread'
							? 'Everything here has been read.'
							: 'No errors or warnings.'}
				/>
			{:else}
				{#each shown as n (n.id)}
					<div
						style="display:flex;gap:9px;align-items:flex-start;padding:9px 10px 9px 9px;border-bottom:var(--line-width) solid var(--border-subtle);border-left:2px solid {n.read
							? 'transparent'
							: look[n.kind].color};background:{n.read ? 'transparent' : 'var(--surface-hover)'}"
					>
						<span style="margin-top:1px;flex:none"><Icon n={look[n.kind].icon} s={13} color={look[n.kind].color} /></span>
						<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:3px">
							<span
								data-selectable
								style="font-size:12px;line-height:1.45;color:{n.read
									? 'var(--text-secondary)'
									: 'var(--text-primary)'};overflow-wrap:anywhere;user-select:text">{n.text}</span
							>
							{#if n.description}
								<span
									data-selectable
									style="display:block;max-height:112px;overflow-y:auto;white-space:pre-wrap;font-size:12px;line-height:1.45;color:var(--text-secondary);overflow-wrap:anywhere;user-select:text"
									>{n.description}</span
								>
							{/if}
							{#if n.reveal}
								<span style="margin:2px 0">
									<Btn variant="ghost" size="sm" icon="folder-open" title={n.reveal} onclick={() => reveal(n.reveal!)}>Show in folder</Btn>
								</span>
							{/if}
							<span
								{@attach fromAction(tip, () => clock(n))}
								style="font-family:var(--font-mono);font-size:var(--text-2xs);color:var(--text-muted)">{age(n)}</span
							>
						</div>
						<button
							onclick={() => notifications.markRead(n.id, !n.read)}
							{@attach fromAction(tip, () => n.read ? 'Mark as unread' : 'Mark as read')}
							aria-label={n.read ? 'Mark as unread' : 'Mark as read'}
							style="flex:none;width:24px;height:24px;display:grid;place-items:center;border:none;background:none;cursor:pointer;color:{n.read
								? 'var(--text-disabled)'
								: look[n.kind].color}"
						>
							{#if n.read}
								<span style="width:8px;height:8px;border-radius:50%;border:var(--line-width) solid currentColor"></span>
							{:else}
								<span style="width:8px;height:8px;border-radius:50%;background:currentColor"></span>
							{/if}
						</button>
						<button
							onclick={() => notifications.remove(n.id)}
							{@attach fromAction(tip, () => 'Remove')}
							aria-label="Remove notification"
							style="flex:none;width:24px;height:24px;display:grid;place-items:center;border:none;background:none;cursor:pointer;color:var(--text-muted)"
						>
							<Icon n="x" s={12} color="currentColor" />
						</button>
					</div>
				{/each}
			{/if}
		</div>
	</div>
{/if}
