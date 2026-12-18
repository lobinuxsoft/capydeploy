<script lang="ts">
	// "Check for updates" button. A newer version also shows the update banner
	// at the top of the window.
	// - default: shows the result inline, under the button.
	// - compact: always-visible header button; the result shows as a toast.
	import { RefreshCw, CircleCheck, CircleAlert, Download } from 'lucide-svelte';
	import { Button } from '$lib/components/ui';
	import { toast } from '$lib/stores/toast';
	import { updater } from '$lib/stores/updater.svelte';

	let { compact = false }: { compact?: boolean } = $props();

	const checking = $derived(updater.manualState === 'checking');

	async function checkWithToast() {
		await updater.manualCheck();
		switch (updater.manualState) {
			case 'up-to-date':
				toast.success(
					'You have the latest version',
					updater.currentVersion ? `CapyDeploy v${updater.currentVersion}` : undefined
				);
				break;
			case 'available':
				if (updater.update)
					toast.info(
						`CapyDeploy v${updater.update.latestVersion} is available`,
						'Use the Update button in the banner.'
					);
				break;
			case 'unsupported':
				toast.warning("This build can't update itself", updater.manualMessage);
				break;
			case 'error':
				toast.error("Couldn't check for updates", updater.manualMessage);
				break;
		}
	}
</script>

{#if compact}
	<Button
		variant="outline"
		size="sm"
		onclick={checkWithToast}
		disabled={checking || updater.busy}
	>
		<RefreshCw class="mr-1.5 h-3.5 w-3.5 {checking ? 'animate-spin' : ''}" />
		{checking ? 'Checking…' : 'Check for updates'}
	</Button>
{:else}
<div class="space-y-2">
	<Button
		variant="outline"
		size="sm"
		onclick={() => updater.manualCheck()}
		disabled={checking || updater.busy}
	>
		<RefreshCw class="mr-1.5 h-3.5 w-3.5 {checking ? 'animate-spin' : ''}" />
		{checking ? 'Checking…' : 'Check for updates'}
	</Button>

	<div class="text-sm" role="status" aria-live="polite">
		{#if updater.manualState === 'up-to-date'}
			<span class="flex items-center gap-1.5 text-success">
				<CircleCheck class="h-4 w-4 shrink-0" />
				You have the latest version{updater.currentVersion ? ` (v${updater.currentVersion})` : ''}.
			</span>
		{:else if updater.manualState === 'available' && updater.update}
			<div class="flex flex-wrap items-center gap-2">
				<Download class="h-4 w-4 shrink-0 text-primary" />
				<span class="flex-1">
					CapyDeploy <strong>v{updater.update.latestVersion}</strong> is available
					<span class="text-muted-foreground">(you have v{updater.update.currentVersion})</span>
				</span>
				{#if updater.phase === 'available'}
					<Button variant="gradient" size="sm" onclick={() => updater.install()}>Update</Button>
				{/if}
			</div>
		{:else if updater.manualState === 'unsupported'}
			<span class="flex items-center gap-1.5 text-muted-foreground">
				<CircleAlert class="h-4 w-4 shrink-0" />
				This build can't update itself: {updater.manualMessage}
			</span>
		{:else if updater.manualState === 'error'}
			<span class="flex items-center gap-1.5 text-destructive">
				<CircleAlert class="h-4 w-4 shrink-0" />
				Couldn't check for updates: {updater.manualMessage}
			</span>
		{/if}
	</div>
</div>
{/if}
