<script lang="ts">
	// Shows a banner when a newer GitHub release exists and installs it on click.
	// The Rust side (capydeploy-updater) picks the right asset, verifies its
	// SHA-256, replaces the app and restarts it.
	import { onMount } from 'svelte';
	import { listen } from '@tauri-apps/api/event';
	import { open } from '@tauri-apps/plugin-shell';
	import { Download, X, ExternalLink, RefreshCw } from 'lucide-svelte';
	import { Button, Progress } from '$lib/components/ui';
	import { CheckForUpdate, InstallUpdate } from '$lib/wailsjs';
	import type { UpdateInfo, UpdateProgress } from '$lib/types';

	const FIRST_CHECK_DELAY_MS = 3_000;
	const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
	const DISMISSED_KEY = 'capydeploy:update-dismissed';

	type Phase = 'idle' | 'available' | 'installing' | 'restarting' | 'error';

	let phase = $state<Phase>('idle');
	let update = $state<UpdateInfo | null>(null);
	let downloaded = $state(0);
	let total = $state<number | null>(null);
	let errorMessage = $state('');

	const percent = $derived(total ? Math.round((downloaded / total) * 100) : 0);

	function formatMB(bytes: number): string {
		return (bytes / (1024 * 1024)).toFixed(1);
	}

	async function check() {
		if (phase === 'installing' || phase === 'restarting') return;
		try {
			const status = await CheckForUpdate();
			if (!status.supported || !status.update) {
				if (phase === 'available') phase = 'idle';
				return;
			}
			if (localStorage.getItem(DISMISSED_KEY) === status.update.latestVersion) return;
			update = status.update;
			phase = 'available';
		} catch (e) {
			// Offline or rate-limited: try again on the next interval.
			console.warn('Update check failed:', e);
		}
	}

	async function install() {
		if (!update) return;
		phase = 'installing';
		downloaded = 0;
		total = update.size || null;
		errorMessage = '';
		try {
			await InstallUpdate();
			phase = 'restarting';
		} catch (e) {
			errorMessage = String(e);
			phase = 'error';
		}
	}

	function dismiss() {
		if (update) localStorage.setItem(DISMISSED_KEY, update.latestVersion);
		phase = 'idle';
	}

	onMount(() => {
		const unlisten = listen<UpdateProgress>('update:progress', (event) => {
			downloaded = event.payload.downloaded;
			if (event.payload.total) total = event.payload.total;
		});
		const first = setTimeout(check, FIRST_CHECK_DELAY_MS);
		const interval = setInterval(check, CHECK_INTERVAL_MS);
		return () => {
			clearTimeout(first);
			clearInterval(interval);
			unlisten.then((fn) => fn());
		};
	});
</script>

{#if phase !== 'idle' && update}
	<div
		class="mb-4 rounded-lg border border-primary/40 bg-primary/10 px-4 py-3 text-sm"
		role="status"
		aria-live="polite"
	>
		{#if phase === 'available'}
			<div class="flex flex-wrap items-center gap-3">
				<Download class="h-4 w-4 shrink-0 text-primary" />
				<span class="flex-1">
					CapyDeploy <strong>v{update.latestVersion}</strong> is available
					<span class="text-muted-foreground">(you have v{update.currentVersion})</span>
				</span>
				{#if update.releaseUrl}
					<Button variant="ghost" size="sm" onclick={() => open(update!.releaseUrl)}>
						<ExternalLink class="mr-1 h-3.5 w-3.5" />
						What's new
					</Button>
				{/if}
				<Button variant="gradient" size="sm" onclick={install}>Update</Button>
				<button
					type="button"
					class="rounded p-1 text-muted-foreground hover:text-foreground"
					title="Remind me with the next version"
					aria-label="Dismiss"
					onclick={dismiss}
				>
					<X class="h-4 w-4" />
				</button>
			</div>
		{:else if phase === 'installing'}
			<div class="space-y-2">
				<div class="flex items-center justify-between">
					<span>Downloading v{update.latestVersion}…</span>
					<span class="text-muted-foreground cd-mono">
						{#if total}{formatMB(downloaded)} / {formatMB(total)} MB ({percent}%){:else}{formatMB(downloaded)} MB{/if}
					</span>
				</div>
				<Progress value={percent} />
			</div>
		{:else if phase === 'restarting'}
			<div class="flex items-center gap-2">
				<RefreshCw class="h-4 w-4 animate-spin text-primary" />
				<span>Update installed. Restarting…</span>
			</div>
		{:else if phase === 'error'}
			<div class="flex flex-wrap items-center gap-3">
				<span class="flex-1 text-destructive">Update failed: {errorMessage}</span>
				<Button variant="outline" size="sm" onclick={install}>Try again</Button>
				<button
					type="button"
					class="rounded p-1 text-muted-foreground hover:text-foreground"
					aria-label="Dismiss"
					onclick={() => (phase = 'available')}
				>
					<X class="h-4 w-4" />
				</button>
			</div>
		{/if}
	</div>
{/if}
