# App review kit: Google (YouTube) and TikTok

## Status (19 Sep 2026)

Done:
- Website live at https://heyjeay.github.io/getrekt_public/ (homepage, /privacy, /terms), published from
  the `gh-pages` branch by `.github/workflows/site.yml` on every change to `site/`.
- Google Search Console: `https://heyjeay.github.io/getrekt_public/` verified (HTML tag in `site/index.html`).
- Google Auth Platform → Branding: homepage, privacy and terms links saved; `heyjeay.github.io` added
  as an authorized domain.
- TikTok: URL prefix `https://heyjeay.github.io/getrekt_public/` verified (file in `site/public/`).
- TikTok Production form filled in (icon, category, description, links, Desktop, Login Kit + redirect,
  Content Posting + Direct Post, three scopes, review explanation). It won't save without a demo video.

Left for you:
1. Record the two demo videos (shot lists below).
2. TikTok: upload the video in the Production form → Save → Submit for review.
3. Google: Data Access → Add or remove scopes → paste the two YouTube scopes → Update → Save. Then
   Audience → Publish app, and Verification Center → Submit (with the video link). If Google rejects
   `heyjeay.github.io` as not owned (only the `/getrekt_public/` prefix is verified; the root
   `heyjeay.github.io` repo is private), a custom domain is the fix.
4. YouTube API audit form (answers below).

Everything needed to take YouTube and TikTok posting out of testing, so anyone can connect without
being on a list. Website pages live in the `getrekt_public` repo (`site/`) and publish to GitHub Pages:

| Page | URL |
|---|---|
| Homepage | https://heyjeay.github.io/getrekt_public/ |
| Privacy policy | https://heyjeay.github.io/getrekt_public/privacy |
| Terms of service | https://heyjeay.github.io/getrekt_public/terms |

Contact email on the pages is set in `site/src/site.ts` (currently the same address shown on Google's
consent screen).

---

## 1. Google: OAuth verification + YouTube API audit

Two separate reviews. Verification removes the "Google hasn't verified this app" warning, the 100-user
cap and the weekly reconnects. The YouTube audit lifts "uploads are forced private" and the ~6
uploads/day quota shared by everyone.

### Blocker to decide first: a domain you own

Google only accepts a homepage and privacy policy on an **authorized domain that you have verified in
Google Search Console**. A `github.io` address is awkward for this: `heyjeay.github.io` can only be
verified with a file at its root, which would need a separate `heyjeay.github.io` repository.

**Recommended:** buy a domain (for example `getrekt.gg` or `getrekt.app`, roughly $10–40 a year), point
it at GitHub Pages (a `CNAME` file in `site/public/` plus a DNS record), and verify it in Search Console
with a DNS TXT record. Build the site with `SITE_BASE=/` so pages live at the domain root. This also
makes the site look official to reviewers.

### Google Auth Platform → Branding (project `getrekt-509013`)

| Field | Value |
|---|---|
| App name | GetRekt |
| User support email | (current) |
| App logo | 120×120 PNG of the app icon. Adding a logo requires verification, which we're doing anyway |
| Application home page | homepage URL |
| Privacy policy link | privacy URL |
| Terms of service link | terms URL |
| Authorized domains | your domain |
| Developer contact | (current) |

### Google Auth Platform → Data Access: scope justifications

Add both scopes, then paste these when asked why each is needed.

**`https://www.googleapis.com/auth/youtube.upload`**
> GetRekt is a Windows game recorder. When the user chooses to post a gameplay clip to YouTube (from
> the clip's Share dialog, or with Auto-post, which the user turns on and which counts down for 5
> seconds so it can be cancelled), GetRekt uploads that single video to the user's own channel with the
> title, description, tags and visibility shown in the app. The scope is used only for that upload. No
> other videos are read, edited or deleted.

**`https://www.googleapis.com/auth/youtube.readonly`**
> Used once after sign-in to read the name of the user's own channel (channels.list with mine=true), so
> GetRekt can show "Posting to <channel>" and warn the user if their Google account has no YouTube
> channel yet (which would make uploads fail). No other YouTube data is read or stored.

Data handling answers: data is stored only on the user's PC (refresh token encrypted with Windows
DPAPI), never sent to our servers (there are none), not shared, and deleted by Disconnect in Settings →
Social (which also revokes the token) or by uninstalling.

### Demo video for Google (upload to YouTube as Unlisted, paste the link)

Record the screen at 1080p with the browser's address bar visible. About 2–3 minutes, no voiceover
needed, but caption each step if you can.

1. Open GetRekt → Settings → Social. Show the YouTube row.
2. Click **Connect**. In the browser, show the Google consent screen **with the address bar visible**:
   the `client_id=771140840936-…` in the URL, the app name "GetRekt" and both permissions listed.
   (Language must be English.)
3. Pick the channel, click Continue/Allow, show "YouTube connected".
4. Back in GetRekt, show "Posting to <channel>". This is the `youtube.readonly` use.
5. Open a clip → **Share** → **YouTube Shorts**: show the title, description, tags and visibility picker.
   Click **Post to YouTube**, show the upload progress, then **Open**, and show the video on YouTube.
   This is the `youtube.upload` use.
6. Settings → Social → **Auto-post Reclips**: tick YouTube, press F4 in a game, show the island countdown
   (and that F4 cancels it).
7. Settings → Social → **Disconnect**, and show that GetRekt's access is gone on
   myaccount.google.com → Security → Third-party connections.

### Submit

Google Auth Platform → Audience → **Publish app** (to "In production"), then Verification Center →
**Submit for verification**. Expect questions by email; reply from the developer contact address.

### YouTube API Services audit and quota extension

Form: https://support.google.com/youtube/contact/yt_api_form ("YouTube API Services - Audit and Quota
Extension Form"). Key answers:

- **What does your app do?** Windows game recorder; users post their own gameplay clips to their own
  channel, one video per action they take.
- **API use:** `videos.insert` (resumable upload) and `channels.list` (mine=true, snippet only).
- **Quota requested:** each upload is 1,600 units. Estimate testers × clips per day (for example 50
  users × 3 uploads = 240,000 units a day). Ask for what you'll realistically need for 6 months.
- **Screenshots:** Share dialog, Settings → Social, the Auto-post countdown.
- **Privacy policy URL** and the demo video link from above.

---

## 2. TikTok: app review for "GetRekt"

The review is for the **Production** app. Copy the Sandbox settings into Production (developers.tiktok.com →
GetRekt → Production):

| Field | Value |
|---|---|
| App icon | the same 1024×1024 icon |
| Category | Photo & Video |
| Description | Game recorder for Windows: clip your best plays, edit them and post straight to TikTok as drafts or posts. |
| Terms of Service URL | terms URL |
| Privacy Policy URL | privacy URL |
| Platforms | Desktop. Web/Desktop URL: homepage URL |
| Login Kit, Desktop redirect URI | `http://127.0.0.1:*/callback/` |
| Content Posting API | Direct Post on |
| Scopes | user.info.basic, video.upload, video.publish |

### "Explain how each product and scope works" (≤1000 characters)

> GetRekt is a Windows game recorder. Login Kit: the user clicks Connect in Settings, signs in on
> TikTok's page (desktop PKCE flow, 127.0.0.1 redirect), and we store the token encrypted on their PC.
> user.info.basic: shows the connected display name. video.upload: in a clip's Share dialog the user
> picks "Send to drafts"; we upload the file (FILE_UPLOAD) to their inbox to finish in TikTok.
> video.publish: "Post now" shows the creator's nickname, a privacy dropdown from creator_info with no
> default, comment/Duet/Stitch checkboxes (off by default, disabled if the creator disabled them),
> commercial content disclosure and the Music Usage Confirmation text; the user presses Post and we
> call Direct Post with exactly those settings, then poll status and tell the user. Auto-post (off by
> default) only sends to drafts after an on-screen 5-second countdown the user can cancel.

(873 characters; TikTok's limit is 1000. Recount after any edit.)

### Demo video for TikTok (mp4, under 50 MB, recorded with the **Sandbox** app)

1. Open GetRekt from the Start menu so the app launch is visible.
2. Settings → Social → TikTok → **Connect** → TikTok's authorize page (show the app name and the
   permissions) → Authorize → "TikTok connected" → GetRekt shows "Posting as <name>" (user.info.basic).
3. Open a clip → **Share** → **TikTok** → **Send to drafts** → **Send to TikTok** → progress → "In your
   TikTok inbox". On a phone, show the inbox notification and the draft opening in TikTok (video.upload).
4. Back in Share → **Post now**: show the nickname, the "Who can see this" dropdown **empty until
   picked**, the three interaction checkboxes unticked, the disclosure toggle and the consent text.
   Pick "Only me", press **Post to TikTok**, show "Posted", then the post on the profile (video.publish).
5. Settings → Social → **Disconnect**.

### After approval

1. Put the **Production** client key and secret into `C:\Users\me\.getrekt\tiktok-client.json` and rebuild.
2. **Reset the Sandbox client secret** (it was pasted in chat on 19 Sep 2026).
3. Apply for the **Direct Post audit** in the Content Posting API product, to allow public posts instead of
   "Only me". The same demo video and UX description apply.
