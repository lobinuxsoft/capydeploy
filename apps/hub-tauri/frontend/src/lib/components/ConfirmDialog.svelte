<script lang="ts">
	import { Button, Dialog } from '$lib/components/ui';
	import { answerConfirm, pendingConfirm } from '$lib/stores/confirm';
</script>

{#if $pendingConfirm}
	<Dialog open title={$pendingConfirm.title} showMascot={false} onclose={() => answerConfirm(false)}>
		<div class="space-y-4 text-sm">
			<p class="break-words">{$pendingConfirm.message}</p>
			<div class="flex justify-end gap-2">
				<Button variant="outline" onclick={() => answerConfirm(false)}>Cancel</Button>
				<Button variant="destructive" onclick={() => answerConfirm(true)}>{$pendingConfirm.action}</Button>
			</div>
		</div>
	</Dialog>
{/if}
