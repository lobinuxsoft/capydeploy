<script lang="ts">
	import '../app.css';
	import type { Snippet } from 'svelte';
	import { Toast } from '$lib/components/ui';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';

	let { children }: { children: Snippet } = $props();
</script>

{@render children()}
<ConfirmDialog />
<Toast />
