<script lang="ts">
	// The glyph of an agent's toast (`toast.agent`): sonner takes a component for a toast's icon, and the toaster hands this
	// one to the notification module when it mounts (`useAgentGlyph`). The glyph is the log's, from the one list.
	import Icon from '../../editor/Icon.svelte';
	import { STATUS_LOOK } from '#lib/status-look';
</script>

<Icon n={STATUS_LOOK.agent.icon} s={16} />
