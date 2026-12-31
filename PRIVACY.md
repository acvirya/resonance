# Resonance Privacy Policy

## Data on your device

Resonance stores your catalogue, favorites, playlists, metadata edits, playback session, listening history, downloads, and cache in local app storage. Raw listening and interaction events are eligible for deletion after 90 days once aggregation has been verified. Daily statistics are retained for 18 months. Historical track totals support statistics and recommendations. The local error log retains errors for up to 30 days.

## Search and playback

When you search, open a track, play audio, use Radio, or download audio, Resonance sends the relevant requests to YouTube or YouTube Music. These services receive network information such as your IP address and the search terms or content IDs relevant to the request. The Windows updater checks for releases on GitHub. [Google Privacy Policy](https://policies.google.com/privacy) · [GitHub Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)

When you subscribe to a channel, Resonance checks YouTube for uploads and profile photos daily while the app is running. It stores subscriptions and profile photos on this device. Unsubscribing removes the channel’s saved profile photo.

## Google Drive sync

Sync is optional. When you choose **Connect Google Drive**, Resonance requests access to its private application folder in Google Drive. The permission is limited to that folder and cannot access your personal Drive documents. Resonance uses the Drive account identifier to keep the local catalogue linked to the same account. Windows stores the refresh token in the operating system credential store. Android obtains an access token through Google Play Services. [Google Drive app data folder](https://developers.google.com/workspace/drive/api/guides/appdata)

Resonance sends Collections, favorites, playlist contents and order, track metadata, and sync revisions and device identifiers directly to Google Drive. Devices connected to the same Google account use this data to exchange changes and verify that their catalogues match. Sync also shares raw listening and interaction events, including timestamps, track IDs, playback positions and device history identifiers. Each device calculates its own statistics and shares a device-specific snapshot of daily statistics for up to 18 months and lifetime totals per track. Devices combine these snapshots locally. Resonance removes expired event batches from Drive during sync after the 90-day retention period. Audio downloads, cache, error logs, audio characteristics, and device settings stay on each device.

Resonance uses data received from the Drive API to provide catalogue sync. Resonance does not send this data to a Resonance server, sell it, or use it for advertising or AI training. Resonance's use of information received from Google APIs adheres to the Google API Services User Data Policy, including the Limited Use requirements. [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy)

To stop syncing on a device, choose **Disconnect** in **Settings → Storage & Sync**. Your local catalogue and the existing sync data in Drive are retained. You can revoke OAuth access from your Google Account. To delete the cloud copy, disconnect every device first, then open **Google Drive → Settings → Manage apps → Resonance → Options → Delete hidden app data**. This removes the shared sync history. Export your catalogue first if you want a portable backup. [Manage Google Account connections](https://myaccount.google.com/connections) · [Delete hidden app data](https://support.google.com/googleone/answer/9004014)

## AI metadata extraction

When you run metadata extraction, Resonance sends the YouTube video title and description to your chosen provider, OpenAI or OpenRouter. Automatic extraction can start these requests in the background. Quotas, charges, and request data handling depend on your account and the provider's policies. Use **Settings** to turn off automatic extraction or disconnect the provider. [OpenAI Privacy Policy](https://openai.com/policies/privacy-policy/) · [OpenRouter Privacy Policy](https://openrouter.ai/privacy)

## Exports and support

You can export your catalogue and data snapshots from **Settings → Storage & Sync**. Export and backup files stay where you save them. **Export diagnostics** creates a report you can review before sharing. You can ask privacy questions on GitHub. Include only the details needed to explain the issue when posting publicly. [Resonance GitHub Issues](https://github.com/acvirya/resonance/issues)
