<script lang="ts">
	import { cn } from '$lib/utils';

	interface Props {
		value?: number;
		max?: number;
		class?: string;
	}

	let { value = 0, max = 100, class: className = '' }: Props = $props();

	const percentage = $derived(Math.min(100, Math.max(0, (value / max) * 100)));
</script>

<!--
	Linear and short on purpose: progress updates arrive several times per
	second, and each one restarts the transition. An ease-in curve starts
	almost still, so a restarted one barely moves and the bar looks stuck.
-->
<div class={cn('relative h-2 w-full overflow-hidden rounded-full bg-secondary', className)}>
	<div
		class="h-full progress-gradient transition-[width] duration-150 ease-linear"
		style="width: {percentage}%"
	></div>
</div>
