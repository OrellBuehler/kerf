import { describe, expect, test } from 'bun:test';
import { agentChatState, getSettings, setSettings } from './api';
import type { SettingsPatch } from './types';

// The browser harness refuses what the backend refuses, through the same call the page makes. The address tables are the
// ones `parse_address` is tested with (`crates/kerf-app/src/agent/provider.rs`).

const refusal = async (patch: SettingsPatch): Promise<string | null> => {
	try {
		await setSettings(patch);
		return null;
	} catch (e) {
		return (e as Error).message;
	}
};

/** What is kept of an address, and whether the server it names is this computer. */
async function kept(raw: string) {
	await setSettings({ agent_provider: 'custom', agent_custom_url: raw });
	const base = (await getSettings()).agent_custom_url;
	const { provider } = await agentChatState();
	await setSettings({ agent_provider: 'anthropic', agent_custom_url: '' });
	return { base, local: provider.local, host: provider.host };
}

describe('a server’s address in the harness', () => {
	test('is kept in the backend’s one spelling', async () => {
		expect(await kept('  HTTP://LocalHost:11434/V1/  ')).toEqual({ base: 'http://localhost:11434/V1', local: true, host: 'localhost:11434' });
		expect((await kept('https://Api.Example.COM:443/api/v1//')).base).toBe('https://api.example.com/api/v1');
		expect((await kept('http://localhost:80')).host).toBe('localhost');
	});

	test('may be plain http for this computer and its network', async () => {
		for (const [raw, local] of [
			['http://localhost:11434/v1', true],
			['http://127.0.0.1:1234/v1', true],
			['http://127.9.8.7', true],
			['http://[::1]:8000/v1', true],
			['http://[::ffff:127.0.0.1]/v1', true],
			['http://10.0.0.5:8000/v1', false],
			['http://172.16.3.4', false],
			['http://192.168.1.5:11434/v1', false],
			['http://[fd00::1]:8000', false],
			['http://[::ffff:192.168.1.5]', false],
			['http://studio.local:1234/v1', false],
			['http://nas:8080/v1', false],
			['HTTP://NAS:8080', false]
		] as const) {
			expect((await kept(raw)).local, raw).toBe(local);
		}
	});

	test('needs https anywhere else, bracketed IPv6 included', async () => {
		for (const raw of [
			'http://example.com/v1',
			'http://localhost.evil.com/v1',
			'http://LOCALHOST.EVIL.COM',
			'http://127.0.0.1.nip.io',
			'http://evil.local.example.com',
			'http://8.8.8.8',
			'http://172.32.0.1',
			'http://169.254.169.254',
			'http://100.64.0.1',
			'http://0.0.0.0:11434',
			'http://[2001:db8::1]',
			'http://[fe80::1]',
			'http://[::ffff:8.8.8.8]'
		]) {
			expect(await refusal({ agent_custom_url: raw }), raw).toMatch(/needs https.*unencrypted/);
			expect((await kept(raw.toLowerCase().replace('http://', 'https://'))).local, raw).toBe(false);
		}
	});

	test('takes a number only as four plain ones', async () => {
		for (const raw of [
			'http://2130706433/v1',
			'http://0x7f000001',
			'http://0x7f.0.0.1',
			'http://0177.0.0.1',
			'http://127.0.0.01',
			'http://127.1',
			'http://192.168.1.05',
			'https://3232235777',
			'http://127.0.0.1.',
			'http://256.1.1.1'
		]) {
			expect(await refusal({ agent_custom_url: raw }), raw).toContain('four plain numbers');
		}
	});

	test('is refused when it could name another server than it seems to, or none', async () => {
		for (const raw of [
			'http://192.168.1.5@evil.com/v1',
			'https://evil.com@192.168.1.5',
			'http://user:secret@localhost:11434',
			'http://localhost:80@evil.com',
			'http://@localhost'
		]) {
			const said = await refusal({ agent_custom_url: raw });
			expect(said, raw).toContain('user name');
			expect(said, raw).not.toContain('secret');
		}
		for (const raw of [
			'localhost:11434',
			'ftp://localhost',
			'file:///etc/passwd',
			'http://',
			'http:///v1',
			'http:localhost',
			'http://local host',
			'http://localhost\\@evil.com',
			'http://localhost\\v1',
			'http://localhost/v1?key=1',
			'http://localhost/v1#x',
			'http://localhost:0',
			'http://localhost:65536',
			'http://localhost:',
			'http://localhost:12a',
			'http://localhost..evil',
			'http://localhost%2eevil.com',
			'http://[::1',
			'http://[evil.com]',
			'http://[::1]x',
			'http://\uff4cocalhost',
			'http://\u212Aerf',
			`https://example.com/${'a'.repeat(2048)}`
		]) {
			expect(await refusal({ agent_custom_url: raw }), raw).not.toBeNull();
		}
		expect((await getSettings()).agent_custom_url).toBe('');
	});
});

describe('a model id in the harness', () => {
	test('is refused when it is not one, and nothing of the write is kept', async () => {
		const before = await getSettings();
		for (const agent_model of ['bad id!', 'vendor/model', 'a'.repeat(81)]) {
			expect(await refusal({ agent_model, agent_custom_model: 'kept' }), agent_model).toContain('letters, digits and - . _ : only');
		}
		expect(await refusal({ agent_openai_model: 'two words' })).toContain('without spaces');
		expect(await getSettings()).toEqual(before);
		expect(await refusal({ agent_model: '' })).toBeNull();
	});
});
