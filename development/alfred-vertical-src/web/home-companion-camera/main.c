// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

// One RTSP/H.264 stream, decoded by Venus and exported as NV12 dma-bufs.
// The URL arrives on stdin so camera credentials never appear in process arguments.
#include "h264_guard.h"
#include <gst/gst.h>
#include <gst/video/video.h>
#include <glib-unix.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Advertise the same plane-layout support as the existing AirPlay receiver.
// Without this, Venus copies padded frames into unixfdsink's shared memory.
static GstPadProbeReturn allocation(GstPad *pad, GstPadProbeInfo *info, gpointer data) {
    (void)pad; (void)data;
    GstQuery *query = GST_PAD_PROBE_INFO_QUERY(info);
    if (GST_QUERY_TYPE(query) == GST_QUERY_ALLOCATION)
        gst_query_add_allocation_meta(query, GST_VIDEO_META_API_TYPE, NULL);
    return GST_PAD_PROBE_OK;
}
static GMainLoop *loop;
static int result;
static gboolean stop(gpointer unused) {
    (void)unused;
    g_main_loop_quit(loop);
    return G_SOURCE_CONTINUE;
}
static gboolean bus_message(GstBus *bus, GstMessage *message, gpointer unused) {
    (void)bus; (void)unused;
    if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_ERROR || GST_MESSAGE_TYPE(message) == GST_MESSAGE_EOS) {
        // Do not print GStreamer's error/debug strings: they may contain credentials.
        if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_ERROR) {
            GError *error = NULL; gchar *debug = NULL;
            gst_message_parse_error(message, &error, &debug);
            GRegex *uri = g_regex_new("rtsps?://[^[:space:]]+", G_REGEX_CASELESS, 0, NULL);
            gchar *safe = g_regex_replace_literal(uri, error ? error->message : "unknown", -1, 0, "[stream]", 0, NULL);
            fprintf(stderr, "camera: error source=%s domain=%s code=%d message=%s\n",
                    GST_OBJECT_NAME(message->src), error ? g_quark_to_string(error->domain) : "unknown",
                    error ? error->code : 0, safe ? safe : "unavailable");
            g_free(safe); g_regex_unref(uri); g_clear_error(&error); g_free(debug);
        } else fputs("camera: end of stream\n", stderr);
        result = 1;
        g_main_loop_quit(loop);
    }
    return G_SOURCE_CONTINUE;
}
static gboolean factories(void) {
    const char *names[] = {"rtspsrc", "rtph264depay", "h264parse", "v4l2h264dec", "unixfdsink", NULL};
    for (int i = 0; names[i]; ++i) {
        GstElementFactory *factory = gst_element_factory_find(names[i]);
        if (!factory) {
            fprintf(stderr, "camera: missing GStreamer element %s\n", names[i]);
            return FALSE;
        }
        gst_object_unref(factory);
    }
    return TRUE;
}
static GstPadProbeReturn clean_access_unit(GstPad *pad, GstPadProbeInfo *info, gpointer data) {
    (void)pad;
    GstBuffer *buffer = GST_PAD_PROBE_INFO_BUFFER(info);
    H264Guard *guard = data;
    GstMapInfo map;
    if (!buffer || !gst_buffer_map(buffer, &map, GST_MAP_READ)) return GST_PAD_PROBE_DROP;
    bool was_ready = guard->ready;
    bool accept = h264_guard_accept(guard, map.data, map.size,
        GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_CORRUPTED),
        GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_DISCONT));
    gst_buffer_unmap(buffer, &map);
    if (!was_ready && guard->ready) fprintf(stderr, "camera: clean random-access picture received\n");
    return accept ? GST_PAD_PROBE_OK : GST_PAD_PROBE_DROP;
}

int main(int argc, char **argv) {
    gst_init(NULL, NULL);
    if (!factories()) return 2;
    if (argc == 2 && !strcmp(argv[1], "--check")) return 0;
    if (argc != 3) { fputs("usage: home-companion-camera SOCKET LATENCY_MS < stream-url\n", stderr); return 2; }
    char url[8192];
    if (!fgets(url, sizeof(url), stdin)) return 2;
    url[strcspn(url, "\r\n")] = 0;
    if (!g_str_has_prefix(url, "rtsp://") && !g_str_has_prefix(url, "rtsps://")) return 2;
    char *end;
    long latency = strtol(argv[2], &end, 10);
    if (*end || latency < 50 || latency > 2000) return 2;
    GError *error = NULL;
    GstElement *pipeline = gst_parse_launch(
        "rtspsrc name=source protocols=tcp drop-on-latency=false tcp-timeout=5000000 "
        "! application/x-rtp,media=video,encoding-name=H264 "
        "! rtph264depay wait-for-keyframe=true request-keyframe=true "
        "! video/x-h264,alignment=au ! h264parse name=parser config-interval=-1 "
        "! video/x-h264,stream-format=byte-stream,alignment=au "
        "! v4l2h264dec capture-io-mode=dmabuf "
        "! video/x-raw(memory:DMABuf) "
        "! queue max-size-buffers=2 max-size-bytes=0 max-size-time=0 leaky=downstream "
        "! unixfdsink name=output sync=false wait-for-connection=true", &error);
    if (!pipeline || error) {
        fprintf(stderr, "camera: cannot construct hardware pipeline: %s\n", error ? error->message : "unknown error");
        g_clear_error(&error);
        if (pipeline) gst_object_unref(pipeline);
        return 2;
    }
    H264Guard guard = {false};
    GstElement *parser = gst_bin_get_by_name(GST_BIN(pipeline), "parser");
    GstPad *encoded = gst_element_get_static_pad(parser, "src");
    gst_pad_add_probe(encoded, GST_PAD_PROBE_TYPE_BUFFER, clean_access_unit, &guard, NULL);
    gst_object_unref(encoded);
    gst_object_unref(parser);
    GstElement *source = gst_bin_get_by_name(GST_BIN(pipeline), "source");
    GstElement *output = gst_bin_get_by_name(GST_BIN(pipeline), "output");
    g_object_set(source, "location", url, "latency", (guint)latency, NULL);
    memset(url, 0, sizeof(url));
    g_object_set(output, "socket-path", argv[1], NULL);
    GstPad *pad = gst_element_get_static_pad(output, "sink");
    gst_pad_add_probe(pad, GST_PAD_PROBE_TYPE_QUERY_DOWNSTREAM, allocation, NULL, NULL);
    gst_object_unref(pad);
    gst_object_unref(source);
    gst_object_unref(output);
    loop = g_main_loop_new(NULL, FALSE);
    GstBus *bus = gst_element_get_bus(pipeline);
    guint watch = gst_bus_add_watch(bus, bus_message, NULL);
    guint term = g_unix_signal_add(SIGTERM, stop, NULL);
    guint interrupt = g_unix_signal_add(SIGINT, stop, NULL);
    if (gst_element_set_state(pipeline, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) result = 1;
    else g_main_loop_run(loop);
    gst_element_set_state(pipeline, GST_STATE_NULL);
    g_source_remove(watch); g_source_remove(term); g_source_remove(interrupt);
    gst_object_unref(bus); gst_object_unref(pipeline); g_main_loop_unref(loop);
    return result;
}
