<script lang="ts">
	// Shows a banner when a newer GitHub release exists and installs it on click.
	// State and checks live in $lib/stores/updater.svelte so the manual
	// "Check for updates" button can drive the same banner.
	import { onMount } from 'svelte';
	import { open } from '@tauri-apps/plugin-shell';
	import { Download, X, ExternalLink, RefreshCw } from 'lucide-svelte';
	import { Button, Progress } from '$lib/components/ui';
	import { updater } from '$lib/stores/updater.svelte';

	const percent = $derived(
		updater.total ? Math.min(100, Math.round((updater.downloaded / updater.total) * 100)) : 0
	);
	// Download done: the app is verifying and swapping files, then restarts.
	const downloadDone = $derived(!!updater.total && updater.downloaded >= updater.total);

	function formatMB(bytes: number): string {
		return (bytes / (1024 * 1024)).toFixed(1);
	}

	onMount(() => updater.start());
</script>

{#if updater.phase !== 'idle' && updater.update}
	{@const update = updater.update}
	<div
		class="mb-4 rounded-lg border border-primary/40 bg-primary/10 px-4 py-3 text-sm"
		role="status"
		aria-live="polite"
	>
		{#if updater.phase === 'available'}
			<div class="flex flex-wrap items-center gap-3">
				<Download class="h-4 w-4 shrink-0 text-primary" />
				<span class="flex-1">
					CapyDeploy <strong>v{update.latestVersion}</strong> is available
					<span class="text-muted-foreground">(you have v{update.currentVersion})</span>
				</span>
				{#if update.releaseUrl}
					<Button variant="ghost" size="sm" onclick={() => open(update.releaseUrl)}>
						<ExternalLink class="mr-1 h-3.5 w-3.5" />
						What's new
					</Button>
				{/if}
				<Button variant="gradient" size="sm" onclick={() => updater.install()}>Update</Button>
				<button
					type="button"
					class="rounded p-1 text-muted-foreground hover:text-foreground"
					title="Remind me with the next version"
					aria-label="Dismiss"
					onclick={() => updater.dismiss()}
				>
					<X class="h-4 w-4" />
				</button>
			</div>
		{:else if updater.phase === 'installing'}
			<div class="space-y-2">
				<div class="flex items-center justify-between">
					<span>{downloadDone ? 'Installing' : 'Downloading'} v{update.latestVersion}…</span>
					<span class="text-muted-foreground cd-mono">
						{#if updater.total}{formatMB(updater.downloaded)} / {formatMB(updater.total)} MB ({percent}%){:else}{formatMB(updater.downloaded)} MB{/if}
					</span>
				</div>
				<Progress value={percent} />
			</div>
		{:else if updater.phase === 'restarting'}
			<div class="flex items-center gap-2">
				<RefreshCw class="h-4 w-4 animate-spin text-primary" />
				<span>Update installed. Restarting…</span>
			</div>
		{:else if updater.phase === 'error'}
			<div class="flex flex-wrap items-center gap-3">
				<span class="flex-1 text-destructive">Update failed: {updater.errorMessage}</span>
				<Button variant="outline" size="sm" onclick={() => updater.install()}>Try again</Button>
				<button
					type="button"
					class="rounded p-1 text-muted-foreground hover:text-foreground"
					aria-label="Dismiss"
					onclick={() => (updater.phase = 'available')}
				>
					<X class="h-4 w-4" />
				</button>
			</div>
		{/if}
	</div>
{/if}
