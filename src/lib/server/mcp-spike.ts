// THROWAWAY SPIKE for research ticket #119 (branch research/mcp-sdk-sveltekit only).
// Verifies that the MCP TypeScript SDK v2 mounts in a SvelteKit `+server.ts` route.
// The token verifier is a fake: one static token stands for one User.
import {
	createMcpHandler,
	getOAuthProtectedResourceMetadataUrl,
	McpServer,
	OAuthError,
	OAuthErrorCode,
	originValidationResponse,
	requireBearerAuth,
	type AuthInfo,
	type OAuthMetadata
} from '@modelcontextprotocol/server';
import * as z from 'zod/v4';
import { getAuthConfig } from '#lib/server/auth/config.js';

const mcpUrl = () => new URL('/mcp', getAuthConfig().origin);

async function verifyAccessToken(token: string): Promise<AuthInfo> {
	if (token !== 'spike-token') throw new OAuthError(OAuthErrorCode.InvalidToken, 'Unknown token');
	return {
		token,
		clientId: 'spike-client',
		scopes: ['tasks'],
		expiresAt: Math.floor(Date.now() / 1000) + 3600,
		resource: mcpUrl(),
		extra: { userId: 'user-from-token' }
	};
}

export const mcpHandler = createMcpHandler(({ authInfo, era }) => {
	const server = new McpServer({ name: 'tasks-spike', version: '0.0.0' });
	server.registerTool(
		'whoami',
		{ description: 'Name the User this connection acts for', inputSchema: z.object({}) },
		async (_args, ctx) => ({
			content: [
				{
					type: 'text',
					text: JSON.stringify({
						era,
						factoryUser: authInfo?.extra?.userId,
						handlerUser: ctx.http?.authInfo?.extra?.userId
					})
				}
			]
		})
	);
	server.registerTool(
		'count_slowly',
		{
			description: 'Emit progress, then answer (forces an SSE response)',
			inputSchema: z.object({ n: z.number() })
		},
		async ({ n }, ctx) => {
			const progressToken = ctx.mcpReq._meta?.progressToken;
			for (let i = 1; i <= n && progressToken !== undefined; i++) {
				await ctx.mcpReq.notify({
					method: 'notifications/progress',
					params: { progressToken, progress: i, total: n }
				});
			}
			return { content: [{ type: 'text', text: `counted to ${n}` }] };
		}
	);
	return server;
});

/** Verifies the bearer token, then hands the request and the verified AuthInfo to the SDK. */
export async function serveMcp(request: Request): Promise<Response> {
	const origin = getAuthConfig().origin;
	const rejected = originValidationResponse(request, [new URL(origin).hostname]);
	if (rejected) return rejected;

	const gate = requireBearerAuth({
		verifier: { verifyAccessToken },
		requiredScopes: ['tasks'],
		resourceMetadataUrl: getOAuthProtectedResourceMetadataUrl(mcpUrl()),
		expectedResource: mcpUrl()
	});
	const auth = await gate(request);
	if (auth instanceof Response) return auth;
	return mcpHandler.fetch(request, { authInfo: auth });
}

export function spikeAuthServerMetadata(): OAuthMetadata {
	const issuer = 'https://auth.example.com';
	return {
		issuer,
		authorization_endpoint: `${issuer}/authorize`,
		token_endpoint: `${issuer}/token`,
		response_types_supported: ['code']
	};
}
