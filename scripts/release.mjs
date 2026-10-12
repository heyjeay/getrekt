#!/usr/bin/env node
// Builds a signed tester release and stages (or publishes) it on heyjeay/getrekt_public.
//
//   npm run release -- 0.1.1            bump everywhere, build, stage in release/v0.1.1/
//   npm run release -- 0.1.1 --publish  ...and create the GitHub release (needs GITHUB_TOKEN)
//   npm run release                     rebuild the current version
//
// Notes come from release-notes/v<version>.md. Installed apps find the update through the
// `latest.json` asset of the newest release, so the release must be published (not draft/prerelease).

import { execSync, spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, join, resolve } from 'node:path'

const debug = false
const REPO = 'heyjeay/getrekt_public'
const KEY_PATH = process.env.GETREKT_SIGNING_KEY ?? join(homedir(), '.tauri', 'getrekt.key')

const root = resolve(import.meta.dirname, '..')
const args = process.argv.slice(2)
const publish = args.includes('--publish')
const requested = args.find((a) => /^\d+\.\d+\.\d+$/.test(a))

const log = (...m) => console.log('[release]', ...m)
const verbose = (...m) => debug && console.log('[release:debug]', ...m)
const fail = (m) => {
  console.error(`[release] ${m}`)
  process.exit(1)
}

// ---------------------------------------------------------------------------
// Version: one number in package.json, tauri.conf.json and Cargo.toml
// ---------------------------------------------------------------------------

const files = {
  pkg: join(root, 'package.json'),
  conf: join(root, 'src-tauri', 'tauri.conf.json'),
  cargo: join(root, 'src-tauri', 'Cargo.toml'),
}
const conf = JSON.parse(readFileSync(files.conf, 'utf8'))
const version = requested ?? conf.version

if (requested && requested !== conf.version) {
  log(`bumping ${conf.version} -> ${requested}`)
  const pkg = JSON.parse(readFileSync(files.pkg, 'utf8'))
  pkg.version = requested
  writeFileSync(files.pkg, JSON.stringify(pkg, null, 2) + '\n')
  conf.version = requested
  writeFileSync(files.conf, JSON.stringify(conf, null, 2) + '\n')
  // Only the [package] version, which is the first `version =` line.
  const cargo = readFileSync(files.cargo, 'utf8').replace(/^version = ".*"$/m, `version = "${requested}"`)
  writeFileSync(files.cargo, cargo)
}

// ---------------------------------------------------------------------------
// Build and sign
// ---------------------------------------------------------------------------

if (!existsSync(KEY_PATH)) fail(`signing key not found at ${KEY_PATH}. Updates can't be signed without it.`)

log(`building GetRekt v${version}…`)
execSync('npx tauri build', {
  cwd: root,
  stdio: 'inherit',
  env: {
    ...process.env,
    TAURI_SIGNING_PRIVATE_KEY: readFileSync(KEY_PATH, 'utf8'),
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? '',
  },
})

// Whisper must be built for the portable CPU baseline, never for this PC's own CPU: a native build
// on a Ryzen 7000 ships AVX-512, and GetRekt then crashes on every CPU without it the moment the
// voice command or captions run. See src-tauri/.cargo/config.toml.
{
  const builds = join(root, 'src-tauri', 'target', 'release', 'build')
  const whisper = readdirSync(builds)
    .filter((name) => name.startsWith('whisper-rs-sys-'))
    .map((name) => join(builds, name, 'out', 'build'))
    .filter((dir) => existsSync(join(dir, 'CMakeCache.txt')))
    .sort((a, b) => statSync(join(b, 'CMakeCache.txt')).mtimeMs - statSync(join(a, 'CMakeCache.txt')).mtimeMs)[0]
  if (!whisper) fail('no Whisper build found to check')
  const cache = readFileSync(join(whisper, 'CMakeCache.txt'), 'utf8')
  const cpuProject = join(whisper, 'ggml', 'src', 'ggml-cpu.vcxproj')
  const project = existsSync(cpuProject) ? readFileSync(cpuProject, 'utf8') : ''
  if (!/^GGML_NATIVE:BOOL=OFF$/m.test(cache) || /AdvancedVectorExtensions512/.test(project)) {
    fail("Whisper was built for this PC's CPU (AVX-512), which crashes GetRekt on most other PCs. Check GGML_* in src-tauri/.cargo/config.toml, then `cargo clean --release -p whisper-rs-sys` and build again.")
  }
  log('whisper built for the portable CPU baseline (AVX2, no AVX-512)')
}

const nsis = join(root, 'src-tauri', 'target', 'release', 'bundle', 'nsis')
const installer = join(nsis, `GetRekt_${version}_x64-setup.exe`)
const signature = `${installer}.sig`
if (!existsSync(installer) || !existsSync(signature)) fail(`build output missing in ${nsis}`)

// ---------------------------------------------------------------------------
// Stage: installer + latest.json + notes
// ---------------------------------------------------------------------------

const notesFile = join(root, 'release-notes', `v${version}.md`)
const notes = existsSync(notesFile) ? readFileSync(notesFile, 'utf8').trim() : 'Bug fixes and improvements.'
if (!existsSync(notesFile)) log(`no ${basename(notesFile)}, using generic notes`)

const tag = `v${version}`
const stage = join(root, 'release', tag)
mkdirSync(stage, { recursive: true })
const assetName = basename(installer)
// Only the files that get uploaded, so the whole folder can be dragged in. The signature lives inside latest.json.
copyFileSync(installer, join(stage, assetName))
// The exe and its symbols stay here, never uploaded: with them, a thread snapshot a tester sends
// in (a .dmp from their logs folder) shows function names and lines instead of addresses.
const symbols = join(stage, 'symbols')
mkdirSync(symbols, { recursive: true })
for (const name of ['getrekt.exe', 'getrekt.pdb']) {
  const built = join(root, 'src-tauri', 'target', 'release', name)
  if (existsSync(built)) copyFileSync(built, join(symbols, name))
  else log(`no ${name} to keep for reading snapshots`)
}

const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    'windows-x86_64': {
      signature: readFileSync(signature, 'utf8').trim(),
      url: `https://github.com/${REPO}/releases/download/${tag}/${assetName}`,
    },
  },
}
writeFileSync(join(stage, 'latest.json'), JSON.stringify(manifest, null, 2) + '\n')
verbose('manifest', manifest)

const sizeMb = (statSync(installer).size / 1024 ** 2).toFixed(1)
log(`staged ${stage}`)
log(`  ${assetName} (${sizeMb} MB)`)
log('  latest.json')
log('  symbols/ (kept here, not uploaded)')

// ---------------------------------------------------------------------------
// Publish
// ---------------------------------------------------------------------------

if (!publish) {
  // Hand-off for a manual upload: the release page pre-filled, and the folder to drag files from.
  const page = `https://github.com/${REPO}/releases/new?${new URLSearchParams({ tag, title: `GetRekt ${tag}`, body: notes })}`
  log('')
  log('Opening the release page and the folder with the files.')
  log(`  1. Drag ${assetName} and latest.json from the folder into the page's attach box`)
  log('  2. Leave "Set as a pre-release" unticked, then click Publish release')
  log(`  page: ${page}`)
  if (!args.includes('--no-open')) {
    // Detached, no shell: the URL's `&`s stay intact, and explorer's exit code of 1 can't throw.
    const run = (command, commandArgs) => spawn(command, commandArgs, { detached: true, stdio: 'ignore' }).unref()
    // The default browser, where you're signed in to GitHub.
    run('rundll32', ['url.dll,FileProtocolHandler', page])
    run('explorer', [`/select,${join(stage, assetName)}`])
  }
  process.exit(0)
}

const token = process.env.GITHUB_TOKEN
if (!token) fail('--publish needs GITHUB_TOKEN (a token with contents:write on the public repo)')

const api = async (url, init = {}) => {
  const response = await fetch(url, {
    ...init,
    headers: { Authorization: `Bearer ${token}`, Accept: 'application/vnd.github+json', ...init.headers },
  })
  if (!response.ok) fail(`${init.method ?? 'GET'} ${url} -> ${response.status} ${await response.text()}`)
  return response.json()
}

log(`publishing ${tag} to ${REPO}…`)
const release = await api(`https://api.github.com/repos/${REPO}/releases`, {
  method: 'POST',
  body: JSON.stringify({ tag_name: tag, name: `GetRekt ${tag}`, body: notes, draft: false, prerelease: false }),
})
for (const [name, type] of [
  [assetName, 'application/vnd.microsoft.portable-executable'],
  ['latest.json', 'application/json'],
]) {
  const body = readFileSync(join(stage, name))
  const upload = release.upload_url.replace(/\{.*\}$/, `?name=${encodeURIComponent(name)}`)
  await api(upload, { method: 'POST', body, headers: { 'Content-Type': type, 'Content-Length': String(body.length) } })
  log(`  uploaded ${name}`)
}
log(`done: ${release.html_url}`)
