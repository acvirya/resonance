// SPDX-License-Identifier: GPL-3.0-or-later
package resonance.youtube;

import com.grack.nanojson.JsonWriter;
import java.io.IOException;
import java.util.*;
import java.util.concurrent.TimeUnit;
import org.schabi.newpipe.extractor.*;
import org.schabi.newpipe.extractor.channel.ChannelInfoItem;
import org.schabi.newpipe.extractor.channel.tabs.ChannelTabs;
import org.schabi.newpipe.extractor.downloader.*;
import org.schabi.newpipe.extractor.exceptions.ParsingException;
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeSearchQueryHandlerFactory;
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeStreamLinkHandlerFactory;
import org.schabi.newpipe.extractor.stream.*;

public final class ResonanceExtractor {
    public static final String AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36";
    private static final ThreadLocal<Long> nextNewsRequest = new ThreadLocal<>();

    private ResonanceExtractor() {}

    public static void beforeRequest() throws IOException {
        Long next = nextNewsRequest.get();
        if (next == null) return;
        try {
            long delay;
            while (next != 0 && (delay = next - System.nanoTime()) > 0)
                TimeUnit.NANOSECONDS.sleep(delay);
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            throw new IOException("Channel scan interrupted", error);
        }
        nextNewsRequest.set(System.nanoTime() + TimeUnit.SECONDS.toNanos(5));
    }

    public static void checkNewsResponse(int status) throws IOException {
        if (nextNewsRequest.get() != null && (status == 429 || status == 403))
            throw new IOException("YouTube HTTP " + status);
    }

    public static String errorMessage(Throwable error) {
        for (Throwable cause = error; cause != null; cause = cause.getCause()) {
            String detail = cause.getMessage();
            if ("YouTube HTTP 429".equals(detail) || "YouTube HTTP 403".equals(detail)) return detail;
        }
        return error.getClass().getSimpleName() + ": " + error.getMessage();
    }

    public static String run(String operation, String... args) throws Exception {
        return switch (operation) {
            case "version" -> "NewPipeExtractor 0.27.1 / Resonance bridge 9";
            case "search" -> search(args[0], args[1].equals("music"), Long.parseLong(args[2]), Integer.parseInt(args[3]));
            case "search-artists" -> searchArtists(args[0], args[1].equals("music"), Long.parseLong(args[2]));
            case "channel-videos" -> channelVideos(args[0], Long.parseLong(args[1]), Integer.parseInt(args[2]));
            case "channel-news" -> channelNews(args[0], Long.parseLong(args[1]));
            case "resolve" -> resolve(args[0]);
            case "metadata" -> metadata(args[0]);
            case "video-text" -> videoText(args[0]);
            default -> throw new IllegalArgumentException("Unknown operation");
        };
    }

    private static String search(String query, boolean music, long offset, int limit) throws Exception {
        if (offset < 0 || limit != 20) throw new IllegalArgumentException("Invalid search page");
        var extractor = ServiceList.YouTube.getSearchExtractor(query,
            List.of(music ? YoutubeSearchQueryHandlerFactory.MUSIC_SONGS : YoutubeSearchQueryHandlerFactory.VIDEOS), "");
        return JsonWriter.string(Map.of("entries", videoPage(extractor, offset, limit)));
    }
    private static Map<String,Object> videoEntry(StreamInfoItem stream) throws Exception {
        String id = YoutubeStreamLinkHandlerFactory.getInstance().getId(stream.getUrl());
        Map<String,Object> entry = new LinkedHashMap<>();
        entry.put("id", id);
        entry.put("title", stream.getName());
        entry.put("duration", Math.max(0, stream.getDuration()));
        entry.put("thumbnail", thumbnail(stream));
        return entry;
    }
    private static String thumbnail(InfoItem item) {
        return item.getThumbnails().isEmpty() ? null : item.getThumbnails().get(0).getUrl();
    }
    private static String searchArtists(String query, boolean music, long offset) throws Exception {
        if (offset < 0 || offset > 30000 || offset % 20 != 0)
            throw new IllegalArgumentException("Invalid artist search page");
        var extractor = ServiceList.YouTube.getSearchExtractor(query,
            List.of(music ? YoutubeSearchQueryHandlerFactory.MUSIC_ARTISTS : YoutubeSearchQueryHandlerFactory.CHANNELS), "");
        var entries = itemPage(extractor, offset, 20, ChannelInfoItem.class, channel -> {
            Map<String,Object> entry = new LinkedHashMap<>();
            entry.put("name", channel.getName());
            entry.put("url", channel.getUrl());
            entry.put("thumbnail", thumbnail(channel));
            return entry;
        });
        return JsonWriter.string(Map.of("entries", entries));
    }
    private static String channelVideos(String id, long offset, int limit) throws Exception {
        if (!id.matches("UC[a-zA-Z0-9_-]{22}") || offset < 0 || limit != 30)
            throw new IllegalArgumentException("Invalid YouTube channel or page");
        var channel = ServiceList.YouTube.getChannelExtractor("https://www.youtube.com/channel/" + id);
        channel.fetchPage();
        if (!channel.getId().equals(id)) throw new IOException("Channel identity changed");
        List<Map<String,Object>> entries = List.of();
        for (var tab : channel.getTabs()) {
            if (!tab.getContentFilters().contains(ChannelTabs.VIDEOS)) continue;
            entries = videoPage(ServiceList.YouTube.getChannelTabExtractor(tab), offset, limit);
            break;
        }
        return JsonWriter.string(Map.of("channel_id", id, "channel", channel.getName(), "entries", entries));
    }
    private static String channelNews(String id, long cutoff) throws Exception {
        if (!id.matches("UC[a-zA-Z0-9_-]{22}") || cutoff <= 0)
            throw new IllegalArgumentException("Invalid YouTube channel or cutoff");
        nextNewsRequest.set(0L);
        try {
            var channel = ServiceList.YouTube.getChannelExtractor("https://www.youtube.com/channel/" + id);
            channel.fetchPage();
            if (!id.equals(channel.getId())) throw new IOException("Channel identity changed");
            Map<String,Object> result = new LinkedHashMap<>();
            try {
                channel.getAvatars().stream()
                    .min(Comparator.comparingInt(image -> Math.abs(image.getWidth() - 160)))
                    .ifPresent(image -> result.put("avatar_url", image.getUrl()));
            } catch (ParsingException | RuntimeException ignored) {
                // Missing optional profile metadata must not suppress the uploads.
            }
            List<Map<String,Object>> entries = List.of();
            for (var tab : channel.getTabs()) {
                if (tab.getContentFilters().contains(ChannelTabs.VIDEOS)) {
                    entries = recentUploads(ServiceList.YouTube.getChannelTabExtractor(tab), cutoff);
                    break;
                }
            }
            result.put("entries", entries);
            return JsonWriter.string(result);
        } finally {
            nextNewsRequest.remove();
        }
    }

    private static List<Map<String,Object>> recentUploads(
            ListExtractor<? extends InfoItem> extractor, long cutoff) throws Exception {
        extractor.fetchPage();
        var page = extractor.getInitialPage();
        List<Map<String,Object>> entries = new ArrayList<>();
        Set<String> continuations = new HashSet<>();
        while (true) {
            boolean reachedCutoff = false;
            for (var item : page.getItems()) {
                if (!(item instanceof StreamInfoItem stream)
                    || stream.getStreamType() != StreamType.VIDEO_STREAM
                    || stream.isShortFormContent() || stream.getUploadDate() == null) continue;
                long publishedAt = stream.getUploadDate().getInstant().toEpochMilli();
                if (publishedAt < cutoff) {
                    reachedCutoff = true;
                    continue;
                }
                var entry = videoEntry(stream);
                entry.put("published_at", publishedAt);
                entries.add(entry);
            }
            if (reachedCutoff || !page.hasNextPage()) return entries;
            page = extractor.getPage(unseenPage(page.getNextPage(), continuations));
        }
    }

    private static Page unseenPage(Page next, Set<String> continuations) throws IOException {
        byte[] body = next.getBody();
        String continuation = next.getUrl() + "\n" + next.getId() + "\n"
            + (body == null ? "" : Base64.getEncoder().encodeToString(body));
        if (!continuations.add(continuation)) throw new IOException("The YouTube page repeated");
        return next;
    }

    private static List<Map<String,Object>> videoPage(ListExtractor<? extends InfoItem> extractor, long offset, int limit) throws Exception {
        return itemPage(extractor, offset, limit, StreamInfoItem.class, ResonanceExtractor::videoEntry);
    }
    @FunctionalInterface
    private interface EntryMapper<T> { Map<String,Object> map(T item) throws Exception; }
    private static <T extends InfoItem> List<Map<String,Object>> itemPage(
            ListExtractor<? extends InfoItem> extractor, long offset, int limit,
            Class<T> type, EntryMapper<T> mapper) throws Exception {
        extractor.fetchPage();
        var page = extractor.getInitialPage();
        List<Map<String,Object>> entries = new ArrayList<>();
        long skipped = 0;
        Set<String> continuations = new HashSet<>();
        while (true) {
            for (var item : page.getItems()) {
                if (!type.isInstance(item) || skipped++ < offset) continue;
                entries.add(mapper.map(type.cast(item)));
                if (entries.size() > limit) return entries;
            }
            if (!page.hasNextPage()) return entries;
            page = extractor.getPage(unseenPage(page.getNextPage(), continuations));
        }
    }
    private static String resolve(String id) throws Exception {
        if (!id.matches("[a-zA-Z0-9_-]{11}")) throw new IllegalArgumentException("Invalid video ID");
        var extractor = ServiceList.YouTube.getStreamExtractor("https://www.youtube.com/watch?v=" + id);
        extractor.fetchPage();
        // HTMLAudio and the range proxy require progressive audio, never inline/DASH manifests.
        var stream = extractor.getAudioStreams().stream()
            .filter(s -> s.isUrl() && s.getDeliveryMethod() == DeliveryMethod.PROGRESSIVE_HTTP)
            .filter(s -> s.getContent().startsWith("https://"))
            .max(Comparator.<AudioStream>comparingInt(s -> s.getFormat() != null && s.getFormat().getSuffix().equals("m4a") ? 1 : 0)
                .thenComparingInt(AudioStream::getAverageBitrate))
            .orElseThrow(() -> new IOException("No progressive audio stream"));
        return JsonWriter.string(Map.of("url", stream.getContent(), "http_headers",
            Map.of("User-Agent", AGENT, "Referer", "https://www.youtube.com/")));
    }
    private static String videoText(String id) throws Exception {
        if (!id.matches("[a-zA-Z0-9_-]{11}")) throw new IllegalArgumentException("Invalid video ID");
        var extractor = ServiceList.YouTube.getStreamExtractor("https://www.youtube.com/watch?v=" + id);
        extractor.fetchPage();
        var description = extractor.getDescription();
        return JsonWriter.string(Map.of("id", extractor.getId(), "title", extractor.getName(),
            "description", description == null ? "" : description.content()));
    }
    private static String metadata(String id) throws Exception {
        if (!id.matches("[a-zA-Z0-9_-]{11}")) throw new IllegalArgumentException("Invalid video ID");
        String version = org.schabi.newpipe.extractor.services.youtube.YoutubeParsingHelper.getYoutubeMusicClientVersion();
        String body = JsonWriter.string(Map.of("context", Map.of("client", Map.of("clientName", "WEB_REMIX", "clientVersion", version, "hl", "en", "gl", "US")), "videoId", id, "isAudioOnly", true));
        var response = NewPipe.getDownloader().post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false",
            Map.of("Content-Type", List.of("application/json")), body.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        if (response.responseCode() != 200) throw new IOException("Music HTTP " + response.responseCode());
        return response.responseBody();
    }
}
