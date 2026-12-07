import { execFileSync } from 'node:child_process';

/**
 * Builds the `tasks` CLI (`cli/`) before the suite, so the `cli-*.e2e.ts` specs run the binary
 * of this checkout against the app (see `e2e/cli.ts`).
 */
export default function globalSetup(): void {
	execFileSync('cargo', ['build', '--locked'], { cwd: 'cli', stdio: 'inherit' });
}
