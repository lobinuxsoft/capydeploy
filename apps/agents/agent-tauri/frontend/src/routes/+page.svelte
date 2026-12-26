<script lang="ts">
	import { Bug } from 'lucide-svelte';
	import { Button } from '$lib/components/ui';
	import { StatusPanel, SteamInfo, ProgressOverlay, AuthorizedHubs, UpdateBanner, CheckForUpdates, ReportProblemDialog } from '$lib/components';

	let reportOpen = $state(false);
</script>

<ProgressOverlay />
<ReportProblemDialog bind:open={reportOpen} />

<div class="min-h-screen">
	<!-- Header with mascot (Decky style) -->
	<div class="m-4 mb-4">
		<div class="cd-header">
			<div class="cd-mascot-wrap">
				<img src="/mascot.gif" alt="CapyDeploy" />
			</div>
			<div class="flex-1">
				<h1 class="cd-title">CapyDeploy Agent</h1>
				<p class="cd-subtitle">Receive games from the Hub</p>
			</div>
			<CheckForUpdates compact />
			<Button
				variant="outline"
				size="sm"
				title="Report a problem"
				onclick={() => (reportOpen = true)}
			>
				<Bug class="h-3.5 w-3.5 md:mr-1.5" />
				<span class="hidden md:inline">Report a problem</span>
			</Button>
		</div>
	</div>

	<div class="px-4 space-y-4">
		<UpdateBanner />
		<StatusPanel />
		<AuthorizedHubs />
		<SteamInfo />
	</div>
</div>
