// Takes the place of the browser in tests: opens the sign-in address of the stand-in and follows it back to Sunucuk.
// Set SUNUCUK_GOOGLE_BROWSER to this file; only debug builds read it.
if (!process.argv[2]?.startsWith('http://127.0.0.1:')) throw new Error('only for the stand-in');
await new Promise(r => setTimeout(r, Number(process.env.SUNUCUK_GOOGLE_WAIT ?? 0)));
const a = await fetch(process.argv[2], { redirect: 'manual' });
const to = a.headers.get('location');
if (to?.startsWith('http://127.0.0.1:')) await fetch(to);
