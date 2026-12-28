import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig, type Plugin } from 'vite';

// The browser bundle must use Svelte's client entry. With a plugin that does
// not match the Vite major, `import { onMount } from 'svelte'` resolved to the
// server entry, where onMount does nothing: the updater never listened for
// progress and the download bar stayed at 0% (#312). Fail the build instead.
function svelteClientEntryGuard(): Plugin {
	let ssr = false;
	return {
		name: 'capydeploy:svelte-client-entry-guard',
		apply: 'build',
		configResolved(config) {
			ssr = !!config.build.ssr;
		},
		generateBundle(_options, bundle) {
			if (ssr) return;
			for (const chunk of Object.values(bundle)) {
				if (chunk.type !== 'chunk') continue;
				const bad = Object.keys(chunk.modules).find((id) =>
					id.replaceAll('\\', '/').includes('/svelte/src/index-server.js')
				);
				if (bad) {
					this.error(
						`the browser bundle includes Svelte's server entry (${bad}); ` +
							'check that @sveltejs/vite-plugin-svelte matches the Vite version'
					);
				}
			}
		}
	};
}

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
	plugins: [tailwindcss(), sveltekit(), svelteClientEntryGuard()],
	// Vite options tailored for Tauri development
	clearScreen: false,
	server: {
		port: 5174,
		strictPort: true,
		host: host || false,
		hmr: host
			? {
					protocol: 'ws',
					host,
					port: 5175
				}
			: undefined,
		watch: {
			ignored: ['**/src-tauri/**']
		}
	}
});
