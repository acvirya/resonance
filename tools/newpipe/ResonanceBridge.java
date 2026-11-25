// SPDX-License-Identifier: GPL-3.0-or-later
// Independent NewPipeExtractor subprocess. No Spotube source is incorporated.
import com.grack.nanojson.JsonWriter;
import java.io.IOException;
import java.io.PrintStream;
import java.net.URI;
import java.net.http.*;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.*;
import org.schabi.newpipe.extractor.*;
import org.schabi.newpipe.extractor.channel.ChannelInfoItem;
import org.schabi.newpipe.extractor.channel.tabs.ChannelTabs;
import org.schabi.newpipe.extractor.downloader.*;
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeSearchQueryHandlerFactory;
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeStreamLinkHandlerFactory;
import org.schabi.newpipe.extractor.stream.*;

public final class ResonanceBridge {
    private static final PrintStream OUTPUT = new PrintStream(System.out, true, StandardCharsets.UTF_8);
    private static final PrintStream ERRORS = new PrintStream(System.err, true, StandardCharsets.UTF_8);
    private static final String AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36";
    private static final HttpClient HTTP = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(15))
        .followRedirects(HttpClient.Redirect.NORMAL).build();
    public static void main(String[] args) {
        try {
            if (args.length == 1 && args[0].equals("version")) {
                OUTPUT.println("NewPipeExtractor 0.27.1 / Resonance bridge 6"); return;
            }
            if (args.length < 2) throw new IllegalArgumentException("Missing operation/input");
            NewPipe.init(new Downloader() {
                @Override public Response execute(Request request) throws IOException {
                    try {
                        HttpRequest.Builder builder = HttpRequest.newBuilder(URI.create(request.url())).timeout(Duration.ofSeconds(25));
                        request.headers().forEach((name, values) -> {
                            if (!Set.of("host", "content-length", "connection").contains(name.toLowerCase(Locale.ROOT)))
                                values.forEach(value -> builder.header(name, value));
                        });
                        if (request.headers().keySet().stream().noneMatch(k -> k.equalsIgnoreCase("User-Agent"))) builder.header("User-Agent", AGENT);
                        byte[] body = request.dataToSend();
                        builder.method(request.httpMethod(), body == null ? HttpRequest.BodyPublishers.noBody() : HttpRequest.BodyPublishers.ofByteArray(body));
                        HttpResponse<String> response = HTTP.send(builder.build(), HttpResponse.BodyHandlers.ofString(StandardCharsets.UTF_8));
                        return new Response(response.statusCode(), "", response.headers().map(), response.body(), response.uri().toString());
                    } catch (InterruptedException e) { Thread.currentThread().interrupt(); throw new IOException(e); }
                }
            });
            switch (args[0]) {
                case "search": search(decodeQuery(args[1]), args[2].equals("music"), Long.parseLong(args[3]), Integer.parseInt(args[4])); break;
                case "search-artists": searchArtists(decodeQuery(args[1]), args[2].equals("music"), Long.parseLong(args[3])); break;
                case "channel-videos": channelVideos(args[1], Long.parseLong(args[2]), Integer.parseInt(args[3])); break;
                case "resolve": resolve(args[1]); break;
                case "metadata": metadata(args[1]); break;
                case "video-text": videoText(args[1]); break;
                default: throw new IllegalArgumentException("Unknown operation");
            }
        } catch (Exception error) {
            ERRORS.println(error.getClass().getSimpleName() + ": " + error.getMessage());
            System.exit(1);
        }
    }
    private static String decodeQuery(String encoded) {
        return new String(Base64.getDecoder().decode(encoded), StandardCharsets.UTF_8);
    }
    private static void search(String query, boolean music, long offset, int limit) throws Exception {
        if (offset < 0 || limit != 20) throw new IllegalArgumentException("Invalid search page");
        var extractor = ServiceList.YouTube.getSearchExtractor(query,
            List.of(music ? YoutubeSearchQueryHandlerFactory.MUSIC_SONGS : YoutubeSearchQueryHandlerFactory.VIDEOS), "");
        OUTPUT.println(JsonWriter.string(Map.of("entries", videoPage(extractor, offset, limit))));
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
    private static void searchArtists(String query, boolean music, long offset) throws Exception {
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
        OUTPUT.println(JsonWriter.string(Map.of("entries", entries)));
    }
    private static void channelVideos(String id, long offset, int limit) throws Exception {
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
        OUTPUT.println(JsonWriter.string(Map.of("channel_id", id, "channel", channel.getName(), "entries", entries)));
    }
    private static List<Map<String,Object>> videoPage(ListExtractor<? extends InfoItem> extractor, long offset, int limit) throws Exception {
        return itemPage(extractor, offset, limit, StreamInfoItem.class, ResonanceBridge::videoEntry);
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
            var next = page.getNextPage();
            byte[] body = next.getBody();
            String continuation = next.getUrl() + "\n" + next.getId() + "\n"
                + (body == null ? "" : Base64.getEncoder().encodeToString(body));
            if (!continuations.add(continuation)) throw new IOException("The YouTube page repeated");
            page = extractor.getPage(next);
        }
    }
    private static void resolve(String id) throws Exception {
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
        OUTPUT.println(JsonWriter.string(Map.of("url", stream.getContent(), "http_headers",
            Map.of("User-Agent", AGENT, "Referer", "https://www.youtube.com/"))));
    }
    private static void videoText(String id) throws Exception {
        if (!id.matches("[a-zA-Z0-9_-]{11}")) throw new IllegalArgumentException("Invalid video ID");
        var extractor = ServiceList.YouTube.getStreamExtractor("https://www.youtube.com/watch?v=" + id);
        extractor.fetchPage();
        var description = extractor.getDescription();
        OUTPUT.println(JsonWriter.string(Map.of("id", extractor.getId(), "title", extractor.getName(),
            "description", description == null ? "" : description.content())));
    }
    private static void metadata(String id) throws Exception {
        if (!id.matches("[a-zA-Z0-9_-]{11}")) throw new IllegalArgumentException("Invalid video ID");
        String version = org.schabi.newpipe.extractor.services.youtube.YoutubeParsingHelper.getYoutubeMusicClientVersion();
        String body = JsonWriter.string(Map.of("context", Map.of("client", Map.of("clientName", "WEB_REMIX", "clientVersion", version, "hl", "en", "gl", "US")), "videoId", id, "isAudioOnly", true));
        var request = HttpRequest.newBuilder(URI.create("https://music.youtube.com/youtubei/v1/next?prettyPrint=false"))
            .timeout(Duration.ofSeconds(25)).header("Content-Type", "application/json").header("User-Agent", AGENT)
            .POST(HttpRequest.BodyPublishers.ofString(body)).build();
        var response = HTTP.send(request, HttpResponse.BodyHandlers.ofString(StandardCharsets.UTF_8));
        if (response.statusCode() != 200) throw new IOException("Music HTTP " + response.statusCode());
        OUTPUT.println(response.body());
    }
}
