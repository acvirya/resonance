// SPDX-License-Identifier: GPL-3.0-or-later
// Independent NewPipeExtractor subprocess. No Spotube source is incorporated.
import resonance.youtube.ResonanceExtractor;
import java.io.IOException;
import java.io.PrintStream;
import java.net.URI;
import java.net.http.*;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.*;
import org.schabi.newpipe.extractor.*;
import org.schabi.newpipe.extractor.downloader.*;

public final class ResonanceBridge {
    private static final PrintStream OUTPUT = new PrintStream(System.out, true, StandardCharsets.UTF_8);
    private static final PrintStream ERRORS = new PrintStream(System.err, true, StandardCharsets.UTF_8);
    private static final HttpClient HTTP = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(15))
        .followRedirects(HttpClient.Redirect.NORMAL).build();
    public static void main(String[] args) {
        try {
            if (args.length == 1 && args[0].equals("version")) {
                OUTPUT.println(ResonanceExtractor.run("version")); return;
            }
            if (args.length < 2) throw new IllegalArgumentException("Missing operation/input");
            NewPipe.init(new Downloader() {
                @Override public Response execute(Request request) throws IOException {
                    ResonanceExtractor.beforeRequest();
                    try {
                        HttpRequest.Builder builder = HttpRequest.newBuilder(URI.create(request.url())).timeout(Duration.ofSeconds(25));
                        request.headers().forEach((name, values) -> {
                            if (!Set.of("host", "content-length", "connection").contains(name.toLowerCase(Locale.ROOT)))
                                values.forEach(value -> builder.header(name, value));
                        });
                        if (request.headers().keySet().stream().noneMatch(k -> k.equalsIgnoreCase("User-Agent"))) builder.header("User-Agent", ResonanceExtractor.AGENT);
                        byte[] body = request.dataToSend();
                        builder.method(request.httpMethod(), body == null ? HttpRequest.BodyPublishers.noBody() : HttpRequest.BodyPublishers.ofByteArray(body));
                        HttpResponse<String> response = HTTP.send(builder.build(), HttpResponse.BodyHandlers.ofString(StandardCharsets.UTF_8));
                        ResonanceExtractor.checkNewsResponse(response.statusCode());
                        return new Response(response.statusCode(), "", response.headers().map(), response.body(), response.uri().toString());
                    } catch (InterruptedException e) { Thread.currentThread().interrupt(); throw new IOException(e); }
                }
            });
            String[] input = Arrays.copyOfRange(args, 1, args.length);
            if (args[0].equals("search") || args[0].equals("search-artists"))
                input[0] = new String(Base64.getDecoder().decode(input[0]), StandardCharsets.UTF_8);
            OUTPUT.println(ResonanceExtractor.run(args[0], input));
        } catch (Exception error) {
            ERRORS.println(ResonanceExtractor.errorMessage(error));
            System.exit(1);
        }
    }
}
