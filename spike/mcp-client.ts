// THROWAWAY SPIKE for research ticket #119: drive the spike endpoint with the
// official SDK client in both protocol eras. Run against `node build`:
//   node spike/mcp-client.ts http://localhost:3999/mcp
import { Client, StreamableHTTPClientTransport } from '@modelcontextprotocol/client';

const url = new URL(process.argv[2] ?? 'http://localhost:3999/mcp');

for (const mode of ['legacy', 'auto'] as const) {
	const client = new Client({ name: 'spike', version: '0.0.0' }, { versionNegotiation: { mode } });
	const transport = new StreamableHTTPClientTransport(url, {
		requestInit: { headers: { Authorization: 'Bearer spike-token' } }
	});
	await client.connect(transport);
	const tools = await client.listTools();
	const whoami = await client.callTool({ name: 'whoami', arguments: {} });
	const progress: number[] = [];
	const counted = await client.callTool(
		{ name: 'count_slowly', arguments: { n: 3 } },
		{ onprogress: (p) => progress.push(p.progress) }
	);
	console.log(
		JSON.stringify({
			mode,
			era: client.getProtocolEra(),
			tools: tools.tools.map((t) => t.name),
			whoami: whoami.content,
			counted: counted.content,
			progress
		})
	);
	await client.close();
}

// Without a token: the client should see the 401 challenge.
try {
	const client = new Client({ name: 'spike', version: '0.0.0' });
	await client.connect(new StreamableHTTPClientTransport(url));
	console.log('unexpected: connected without a token');
} catch (error) {
	console.log('no token ->', (error as Error).constructor.name, (error as Error).message);
}
