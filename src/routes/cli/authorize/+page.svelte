<script lang="ts">
	import { m } from '#lib/paraglide/messages.js';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
</script>

<svelte:head>
	<title>{m.cli_authorize_title()} · Tasks</title>
</svelte:head>

<section aria-labelledby="authorize-heading">
	<h1 id="authorize-heading">{m.cli_authorize_title()}</h1>
	<p class="question">{m.cli_authorize_question({ name: data.request.name })}</p>
	<p class="muted">{m.cli_authorize_hint()}</p>

	<form method="POST">
		<input type="hidden" name="port" value={data.request.port} />
		<input type="hidden" name="state" value={data.request.state} />
		<input type="hidden" name="code_challenge" value={data.request.codeChallenge} />
		<input type="hidden" name="name" value={data.request.name} />
		<div class="actions">
			<button type="submit" class="secondary" formaction="?/cancel">
				{m.cli_authorize_cancel()}
			</button>
			<button type="submit" class="primary" formaction="?/allow">
				{m.cli_authorize_allow()}
			</button>
		</div>
	</form>
</section>

<style>
	section {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		max-width: 36rem;
	}

	.question {
		overflow-wrap: anywhere;
	}

	.muted {
		color: var(--muted);
	}

	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}

	button {
		padding: var(--space-2) var(--space-4);
		border-radius: var(--radius-md);
		font-weight: 700;
	}

	.primary {
		background: var(--accent-purple);
		border: 1px solid var(--accent-purple);
		color: var(--on-accent);
	}

	.secondary {
		background: transparent;
		border: 1px solid var(--border);
	}

	.secondary:hover {
		background: var(--surface-hover);
	}
</style>
