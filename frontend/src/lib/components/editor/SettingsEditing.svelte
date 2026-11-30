<script lang="ts">
	import SettingRow from './SettingRow.svelte';
	import Switch from './Switch.svelte';
	import Btn from './Btn.svelte';
	import { settings } from '#lib/settings.svelte';
	import { LENGTH_RANGE, clampSeconds, secondsLabel } from '#lib/editing-prefs';

	/** The field edits a number of seconds; a stepper either side moves it by half a second. */
	function commit(which: 'still_seconds' | 'title_seconds', raw: string, el?: HTMLInputElement) {
		const next = clampSeconds(raw, settings.editing[which]);
		if (el) el.value = String(next);
		void settings.setEditing({ [which]: next });
	}
</script>

{#snippet length(which: 'still_seconds' | 'title_seconds', label: string)}
	<div style="display:flex;align-items:center;gap:6px">
		<Btn
			size="sm"
			variant="secondary"
			aria-label="Shorter {label}"
			disabled={settings.editing[which] <= LENGTH_RANGE.min}
			onclick={() => commit(which, String(settings.editing[which] - LENGTH_RANGE.step))}>−</Btn
		>
		<input
			type="number"
			min={LENGTH_RANGE.min}
			max={LENGTH_RANGE.max}
			step={LENGTH_RANGE.step}
			value={settings.editing[which]}
			aria-label="{label} in seconds"
			data-testid="editing-{which}"
			onchange={(e) => commit(which, e.currentTarget.value, e.currentTarget)}
			style="width:64px;height:28px;padding:0 8px;text-align:right;background:var(--surface-inset);color:var(--text-primary);border:var(--line-width) solid var(--border-default);border-radius:var(--radius-sm);font-family:var(--font-mono);font-size:12px"
		/>
		<span style="font-size:12px;color:var(--text-muted);width:10px">s</span>
		<Btn
			size="sm"
			variant="secondary"
			aria-label="Longer {label}"
			disabled={settings.editing[which] >= LENGTH_RANGE.max}
			onclick={() => commit(which, String(settings.editing[which] + LENGTH_RANGE.step))}>+</Btn
		>
	</div>
{/snippet}

<SettingRow
	id="snap-default"
	for="sw-snap-default"
	label="Snapping on when Kerf starts"
	hint="Clips, the playhead, markers and bar lines pull a drag to them. This is only how a session starts."
	detail="The magnet in the timeline toolbar, and Edit › Snapping, still turn it on or off while you work."
>
	<Switch
		id="sw-snap-default"
		label="Snapping on when Kerf starts"
		testid="editing-snap"
		checked={settings.editing.snap}
		onchange={(on) => void settings.setEditing({ snap: on })}
	/>
</SettingRow>

<SettingRow
	id="park-playhead"
	for="sw-park-playhead"
	label="Move the playhead to the clip you select in Color and Motion"
	hint="Selecting a clip the playhead is not on, or entering Color or Motion with one selected, puts the playhead on its first frame (not while playing)."
	detail="There the Preview and the scopes are what you judge a look or a move by, and they show the frame under the playhead. In the other workspaces a click only selects, so you can pick a clip and cut it at the playhead."
>
	<Switch
		id="sw-park-playhead"
		label="Move the playhead to the clip you select in Color and Motion"
		testid="editing-park-playhead"
		checked={settings.editing.park_playhead}
		onchange={(on) => void settings.setEditing({ park_playhead: on })}
	/>
</SettingRow>

<SettingRow
	id="still-length"
	label="Length of a still image"
	hint="How long a photo or graphic lasts when it is added to the timeline."
	detail="A still has no footage to run out of, so it can be trimmed to any length afterwards."
>
	{@render length('still_seconds', 'still image length')}
</SettingRow>

<SettingRow
	id="title-length"
	label="Length of a new title"
	hint="How long a title lasts when it is added at the playhead ({secondsLabel(settings.editing.title_seconds)} now)."
>
	{@render length('title_seconds', 'title length')}
</SettingRow>

<SettingRow
	id="ask-tags"
	for="sw-ask-tags"
	label="Ask for tags after importing"
	hint="Importing media opens a prompt to tag the new files, so an agent can find them and build a cut by a tag."
	detail="A tag is a word or a name and a value: location: Cumbuco, rider: Orell, jump. Skip closes the prompt; tags can always be added later from the bin or the Inspector."
>
	<Switch
		id="sw-ask-tags"
		label="Ask for tags after importing"
		testid="ask-tags-on-import"
		checked={settings.askTagsOnImport}
		onchange={(on) => void settings.setAskTagsOnImport(on)}
	/>
</SettingRow>
