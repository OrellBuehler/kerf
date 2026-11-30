<script lang="ts">
	// A two-state setting, drawn as a switch (`.k-switch` in `styles/controls.css`: a track with a knob, left when off,
	// right on the amber when on) and still the native checkbox under it (`role="switch"`), so Space flips it, a click
	// on its label does too, and `SettingRow`'s name (`for`) toggles it. It sits in a label with room around it, so the
	// press does not have to land on the track. With `text`, the words beside the switch are part of the label.
	let {
		checked,
		label,
		id = undefined,
		text = undefined,
		disabled = false,
		pending = false,
		testid = undefined,
		onchange
	}: {
		checked: boolean;
		/** The accessible name. */
		label: string;
		/** The input's id, for a `SettingRow`'s `for`. */
		id?: string;
		text?: string;
		disabled?: boolean;
		/** An edit is in flight: the switch ignores a press but keeps keyboard focus, which `disabled` would drop (see `Btn`). */
		pending?: boolean;
		testid?: string;
		/** The new state, and the box itself (to put back when the change is refused). */
		onchange: (checked: boolean, box: HTMLInputElement) => void;
	} = $props();
</script>

<label
	data-switch
	style="display:inline-flex;align-items:center;justify-content:{text ? 'flex-start' : 'center'};gap:8px;{text
		? 'font-size:12px;color:var(--text-primary);padding:6px 0'
		: 'width:36px;height:28px;margin:-5px -4px'};cursor:{disabled ? 'default' : 'pointer'}"
>
	<input
		{id}
		class="k-switch"
		type="checkbox"
		role="switch"
		aria-label={label}
		data-testid={testid}
		{checked}
		{disabled}
		aria-disabled={pending ? 'true' : undefined}
		onclick={(e) => {
			// A box flips as it is pressed; an edit in flight holds it where it was.
			if (pending) e.preventDefault();
		}}
		onchange={(e) => {
			if (!pending) onchange(e.currentTarget.checked, e.currentTarget);
		}}
	/>
	{#if text}{text}{/if}
</label>
