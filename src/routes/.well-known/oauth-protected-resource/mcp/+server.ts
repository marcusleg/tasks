// THROWAWAY SPIKE for research ticket #119.
import { oauthMetadataResponse } from '@modelcontextprotocol/server';
import type { RequestHandler } from './$types';
import { getAuthConfig } from '#lib/server/auth/config.js';
import { spikeAuthServerMetadata } from '#lib/server/mcp-spike.js';

export const fallback: RequestHandler = ({ request }) =>
	oauthMetadataResponse(request, {
		oauthMetadata: spikeAuthServerMetadata(),
		resourceServerUrl: new URL('/mcp', getAuthConfig().origin),
		scopesSupported: ['tasks'],
		resourceName: 'Tasks'
	}) ?? new Response('Not found', { status: 404 });
