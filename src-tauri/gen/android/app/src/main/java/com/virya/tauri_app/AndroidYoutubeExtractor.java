// SPDX-License-Identifier: GPL-3.0-or-later
package com.virya.tauri_app;

import android.os.SystemClock;
import com.grack.nanojson.JsonWriter;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.schabi.newpipe.extractor.NewPipe;
import org.schabi.newpipe.extractor.downloader.Downloader;
import org.schabi.newpipe.extractor.downloader.Request;
import org.schabi.newpipe.extractor.downloader.Response;
import resonance.youtube.ResonanceExtractor;

public final class AndroidYoutubeExtractor extends Downloader {
    private static final int MAX_BYTES = 8 * 1024 * 1024;
    private static final ThreadLocal<Long> deadline = new ThreadLocal<>();

    static {
        NewPipe.init(new AndroidYoutubeExtractor());
    }

    private AndroidYoutubeExtractor() {}

    // Called from a Rust blocking worker through JNI.
    public static String run(String operation, String input) {
        deadline.set(SystemClock.elapsedRealtime() + (operation.equals("channel-news") ? 295_000 : 85_000));
        try {
            JSONArray arguments = new JSONArray(input);
            String[] values = new String[arguments.length()];
            for (int i = 0; i < values.length; i++) values[i] = arguments.getString(i);
            String output = operation.equals("yt-dlp")
                ? AndroidYtDlp.run(values)
                : ResonanceExtractor.run(operation, values);
            return JsonWriter.string(Map.of("output", output));
        } catch (Exception | LinkageError error) {
            String message = ResonanceExtractor.errorMessage(error);
            return JsonWriter.string(Map.of("error", message.substring(0, Math.min(message.length(), 1000))));
        } finally {
            deadline.remove();
        }
    }

    @Override public Response execute(Request request) throws IOException {
        ResonanceExtractor.beforeRequest();
        HttpURLConnection connection = (HttpURLConnection) new URL(request.url()).openConnection();
        try {
            connection.setConnectTimeout(timeout(15_000));
            connection.setReadTimeout(timeout(25_000));
            connection.setRequestMethod(request.httpMethod());
            connection.setRequestProperty("User-Agent", ResonanceExtractor.AGENT);
            for (var header : request.headers().entrySet()) {
                // Leave decompression and transport headers to Android's HTTP client.
                String name = header.getKey();
                if (name.equalsIgnoreCase("Accept-Encoding") || name.equalsIgnoreCase("Host")
                    || name.equalsIgnoreCase("Content-Length") || name.equalsIgnoreCase("Connection")) continue;
                connection.setRequestProperty(name, String.join(", ", header.getValue()));
            }
            byte[] body = request.dataToSend();
            if (body != null) {
                connection.setDoOutput(true);
                try (var output = connection.getOutputStream()) { output.write(body); }
            }
            int code = connection.getResponseCode();
            ResonanceExtractor.checkNewsResponse(code);
            Map<String, List<String>> headers = new LinkedHashMap<>(connection.getHeaderFields());
            headers.remove(null);
            try (InputStream stream = code >= 400 ? connection.getErrorStream() : connection.getInputStream()) {
                return new Response(code, connection.getResponseMessage(), headers, responseBody(stream),
                    connection.getURL().toString());
            }
        } finally {
            connection.disconnect();
        }
    }

    private static String responseBody(InputStream stream) throws IOException {
        if (stream == null) return "";
        byte[] chunk = new byte[8192];
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        for (int length; (length = stream.read(chunk)) != -1;) {
            timeout(25_000);
            if (bytes.size() + length > MAX_BYTES) throw new IOException("The YouTube response is too large");
            bytes.write(chunk, 0, length);
        }
        return new String(bytes.toByteArray(), StandardCharsets.UTF_8);
    }

    private static int timeout(int maximum) throws IOException {
        Long end = deadline.get();
        long remaining = end == null ? maximum : end - SystemClock.elapsedRealtime();
        if (remaining <= 0) throw new IOException("The YouTube request timed out");
        return (int) Math.min(maximum, remaining);
    }
}
