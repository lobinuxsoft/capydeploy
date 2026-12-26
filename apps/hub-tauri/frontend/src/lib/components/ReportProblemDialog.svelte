<script lang="ts">
	// "Report a problem": shows what the GitHub issue will say about this setup
	// and opens the prefilled bug form in the browser. Nothing is sent from here.
	import { open as openExternal } from '@tauri-apps/plugin-shell';
	import { Copy, ExternalLink, Loader2 } from 'lucide-svelte';
	import { Button, Dialog } from '$lib/components/ui';
	import { toast } from '$lib/stores/toast';
	import { copyText } from '$lib/utils';
	import { GetIssueReport } from '$lib/wailsjs';
	import type { IssueReport } from '$lib/types';

	let { open = $bindable(false) }: { open?: boolean } = $props();

	let report = $state<IssueReport | null>(null);
	let errorMessage = $state('');

	async function load() {
		report = null;
		errorMessage = '';
		try {
			report = await GetIssueReport();
		} catch (e) {
			errorMessage = String(e);
		}
	}

	// Read again on every open: the connected device may have changed.
	$effect(() => {
		if (open) load();
	});

	// The dialog stays open: the system can fail to start a browser without
	// telling us, and "Copy link" has to be at hand then.
	async function openInBrowser(url: string) {
		try {
			await openExternal(url);
		} catch (e) {
			toast.error("Couldn't open the browser", `${e}. Use "Copy link" and paste it there.`);
		}
	}

	async function copyLink(url: string) {
		if (await copyText(url)) toast.success('Link copied', 'Paste it in a browser to finish the report.');
		else toast.error("Couldn't copy the link");
	}
</script>

<Dialog bind:open title="Report a problem">
	<div class="space-y-4 text-sm">
		<p>
			This opens a GitHub issue in your browser with the details below already filled in. You
			describe what happened there, and nothing is sent until you submit it. You need a GitHub
			account.
		</p>

		{#if report}
			{@const { environment, url, securityUrl } = report}
			<pre
				class="cd-mono select-text whitespace-pre-wrap break-words rounded-md border border-border bg-background/50 p-3 text-xs">{environment}</pre>

			<p class="text-xs text-muted-foreground">
				Issues are public. Leave out pairing codes, tokens, API keys, IP addresses and anything
				else you want to keep private. For a security problem,
				<button
					type="button"
					class="cd-text-primary hover:underline"
					onclick={() => openInBrowser(securityUrl)}>report it in private</button
				>.
			</p>

			<div class="flex justify-end gap-2">
				<Button variant="outline" onclick={() => copyLink(url)}>
					<Copy class="mr-2 h-4 w-4" />
					Copy link
				</Button>
				<Button variant="gradient" onclick={() => openInBrowser(url)}>
					<ExternalLink class="mr-2 h-4 w-4" />
					Continue on GitHub
				</Button>
			</div>
		{:else if errorMessage}
			<p class="text-destructive">Couldn't prepare the report: {errorMessage}</p>
		{:else}
			<Loader2 class="h-4 w-4 animate-spin" />
		{/if}
	</div>
</Dialog>
