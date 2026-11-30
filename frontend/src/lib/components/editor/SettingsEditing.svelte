<script lang="ts">
	import SettingRow from './SettingRow.svelte';
	import Switch from './Switch.svelte';
	import NumberField from './NumberField.svelte';
	import { settings } from '#lib/settings.svelte';
	import { LENGTH_RANGE, secondsLabel } from '#lib/editing-prefs';
</script>

<!-- A number of seconds, in the kit's number box: the arrows move it by half a second (Shift five), a typed length is held
     to the range and the half second (`outside="clamp"`: this field always held one there, as `clampSeconds` holds a
     stored one), and it is written once, on Enter or when the box is left. -->
{#snippet length(which: 'still_seconds' | 'title_seconds', label: string)}
	<NumberField
		label="{label} in seconds"
		testid="editing-{which}"
		value={settings.editing[which]}
		min={LENGTH_RANGE.min}
		max={LENGTH_RANGE.max}
		step={LENGTH_RANGE.step}
		outside="clamp"
		unit="s"
		onCommit={(v) => {
			if (v !== null) void settings.setEditing({ [which]: v });
		}}
	/>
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
