// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
// Native H.264/MP4 video; DMA-BUF to the UI, PCM to the existing body mixer.
#include <gst/gst.h>
#include <gst/video/video.h>
#include <glib-unix.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <signal.h>
static GstElement *player,*video_output;
static GMainLoop *loop;
static guint bus_watch;
static guint seek_number;
static gint64 audio_delay;
static gint generation;
enum { VIDEO_SEEK = 1, AUDIO_SEEK = 2 };
static gboolean playing=FALSE,hls,audio_only,audio_pending,video_source;
static gint seekable = -1;
static gint frames,audio_buffers,preparing,armed,seek_sent;
enum { AUDIO_SEGMENT_READY, AUDIO_WAIT_FLUSH, AUDIO_WAIT_SEGMENT };
static gint audio_seek_phase;
static gint64 seek_target,started,last_output;
static gint old_video,old_audio;
typedef struct { gint *count; GstClockTime drop_before; } Output;
static Output video_samples={&frames,GST_CLOCK_TIME_NONE};
static Output audio_samples={&audio_buffers,GST_CLOCK_TIME_NONE};
static int result;
static char uri[4098];
static const char *socket_path;
static gboolean initial_seek(gpointer data);
static void ended(void){playing=FALSE;g_printerr("HC_VIDEO {\"ended\":true}\n");g_main_loop_quit(loop);}
static void fail(const char *reason){g_printerr("HC_VIDEO {\"error\":\"%s\"}\n",reason);result=1;g_main_loop_quit(loop);}
static GstPadProbeReturn allocation(GstPad *pad,GstPadProbeInfo *info,gpointer data){
 (void)pad;(void)data;GstQuery *q=GST_PAD_PROBE_INFO_QUERY(info);
 if(GST_QUERY_TYPE(q)==GST_QUERY_ALLOCATION)gst_query_add_allocation_meta(q,GST_VIDEO_META_API_TYPE,NULL);
 return GST_PAD_PROBE_OK;
}
static GstPadProbeReturn output_sample(GstPad *pad,GstPadProbeInfo *info,gpointer data){
 (void)pad;
 Output *output=data;
 if(GST_PAD_PROBE_INFO_TYPE(info)&(GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM|GST_PAD_PROBE_TYPE_EVENT_FLUSH)){
  GstEvent *event=GST_PAD_PROBE_INFO_EVENT(info);
  if(audio_only){
   if(GST_EVENT_TYPE(event)==GST_EVENT_FLUSH_STOP)
    g_atomic_int_compare_and_exchange(&audio_seek_phase,AUDIO_WAIT_FLUSH,AUDIO_WAIT_SEGMENT);
   if(GST_EVENT_TYPE(event)==GST_EVENT_SEGMENT)
    g_atomic_int_compare_and_exchange(&audio_seek_phase,AUDIO_WAIT_SEGMENT,AUDIO_SEGMENT_READY);
  }
  if(hls&&seek_target>0&&GST_EVENT_TYPE(event)==GST_EVENT_SEGMENT){
   const GstSegment *segment;
   gst_event_parse_segment(event,&segment);
   if(segment->format!=GST_FORMAT_TIME)return GST_PAD_PROBE_OK;
   guint64 target=seek_target*GST_SECOND;
   guint64 start=gst_segment_position_from_stream_time(segment,GST_FORMAT_TIME,target);
   if(GST_CLOCK_TIME_IS_VALID(start)&&start>segment->start){
    // Decode from the preceding key frame. Clip at the output so the H.264
    // decoder receives its references and both sinks start at the requested time.
    GstSegment clipped=*segment;
    clipped.start=clipped.position=start;
    clipped.time=target;
    GstEvent *replacement=gst_event_new_segment(&clipped);
    gst_event_set_seqnum(replacement,gst_event_get_seqnum(event));
    GST_PAD_PROBE_INFO_DATA(info)=replacement;
    gst_event_unref(event);
    output->drop_before=start;
   }
  }
  return GST_PAD_PROBE_OK;
 }
 if(audio_only&&g_atomic_int_get(&audio_seek_phase)!=AUDIO_SEGMENT_READY)return GST_PAD_PROBE_DROP;
 GstClockTime pts=GST_BUFFER_PTS(GST_PAD_PROBE_INFO_BUFFER(info));
 if(GST_CLOCK_TIME_IS_VALID(output->drop_before)&&GST_CLOCK_TIME_IS_VALID(pts)&&pts<output->drop_before)
  return GST_PAD_PROBE_DROP;
 g_atomic_int_inc(output->count);
 return GST_PAD_PROBE_OK;
}
static GstPadProbeReturn encoded_stream(GstPad *pad, GstPadProbeInfo *info, gpointer data){
 (void)pad;
 int stream=GPOINTER_TO_INT(data);
 if(GST_PAD_PROBE_INFO_TYPE(info)&GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM){
  GstEvent *event=GST_PAD_PROBE_INFO_EVENT(info);
  if(GST_EVENT_TYPE(event)==GST_EVENT_SEGMENT&&(g_atomic_int_get(&seek_sent)&stream))
   g_atomic_int_and(&preparing,~stream);
 }
 if((GST_PAD_PROBE_INFO_TYPE(info)&GST_PAD_PROBE_TYPE_BUFFER)&&(g_atomic_int_get(&preparing)&stream)){
  if(stream==VIDEO_SEEK&&g_atomic_int_compare_and_exchange(&armed,0,1))
   g_idle_add(initial_seek,GINT_TO_POINTER(g_atomic_int_get(&generation)));
  return GST_PAD_PROBE_DROP;
 }
 return GST_PAD_PROBE_OK;
}
static gboolean factories(void){
 const char *names[]={"souphttpsrc","qtdemux","queue","h264parse","v4l2h264dec","unixfdsink","decodebin","audioconvert","audioresample","fdsink",NULL};
 for(int i=0;names[i];i++){GstElementFactory *f=gst_element_factory_find(names[i]);if(!f){g_printerr("HC_VIDEO {\"error\":\"missing_component\"}\n");return FALSE;}gst_object_unref(f);}return TRUE;
}
static gboolean audio_factories(void){
 const char *names[]={"souphttpsrc","queue2","decodebin","audioconvert","audioresample","fdsink",NULL};
 for(int i=0;names[i];i++){
  GstElementFactory *factory=gst_element_factory_find(names[i]);
  if(!factory){g_printerr("HC_VIDEO {\"error\":\"missing_component\"}\n");return FALSE;}
  gst_object_unref(factory);
 }
 return TRUE;
}
static gboolean bus(GstBus *b,GstMessage *message,gpointer data){
 (void)b;(void)data;
 if(GST_MESSAGE_TYPE(message)==GST_MESSAGE_ERROR){
  GError *error=NULL;
  gst_message_parse_error(message,&error,NULL);
  const char *reason="decoder";
  if(error&&error->domain==GST_RESOURCE_ERROR)reason="network_or_device";
  else if(error&&error->domain==GST_STREAM_ERROR)reason="media_format";
  g_printerr("HC_VIDEO_DIAGNOSTIC source=%s domain=%s code=%d\n",
             GST_OBJECT_NAME(GST_MESSAGE_SRC(message)),error?g_quark_to_string(error->domain):"unknown",error?error->code:0);
  g_clear_error(&error);
  fail(reason);
 }
 if(GST_MESSAGE_TYPE(message)==GST_MESSAGE_EOS&&!g_atomic_int_get(&preparing))ended();
 return G_SOURCE_CONTINUE;
}
static void destroy_pipeline(void){
 if(bus_watch){g_source_remove(bus_watch);bus_watch=0;}
 if(player){gst_element_set_state(player,GST_STATE_NULL);gst_object_unref(player);player=NULL;}
 if(video_output){gst_object_unref(video_output);video_output=NULL;}
}
static gboolean build_pipeline(gint64 target){
 g_atomic_int_inc(&generation);destroy_pipeline();g_atomic_int_set(&frames,0);g_atomic_int_set(&audio_buffers,0);g_atomic_int_set(&preparing,target>0?(VIDEO_SEEK|AUDIO_SEEK):0);seekable=-1;g_atomic_int_set(&armed,0);g_atomic_int_set(&seek_sent,0);seek_target=target;video_samples.drop_before=audio_samples.drop_before=GST_CLOCK_TIME_NONE;started=last_output=g_get_monotonic_time();old_video=old_audio=0;
 GError *error=NULL;
 const char *demux=hls?"application/x-hls ! hlsdemux2 name=demux demux.video_00"
                      :"qtdemux name=demux demux.video_0";
 const char *audio_source=hls?"demux.audio_00":"demux.audio_0";
 const char *audio_decoder=hls?"aacparse ! avdec_aac":"decodebin";
 gchar *pipeline=g_strconcat("souphttpsrc name=source automatic-redirect=false timeout=5 ! ",demux,
  " ! queue ! h264parse name=parser config-interval=-1 disable-passthrough=true ! video/x-h264,stream-format=byte-stream,alignment=au ! v4l2h264dec capture-io-mode=dmabuf ! "
  "queue max-size-buffers=3 max-size-bytes=0 max-size-time=0 ! capsfilter caps=\"video/x-raw(memory:DMABuf),format=(string)DMA_DRM,drm-format=(string)NV12;video/x-raw(memory:DMABuf),format=(string)NV12\" ! unixfdsink name=frames enable-last-sample=false sync=true async=false wait-for-connection=true "
  ,audio_source," ! queue name=audioinput ! ",audio_decoder," ! audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate=48000,channels=2,layout=interleaved ! fdsink name=pcm fd=1 enable-last-sample=false sync=true async=false",NULL);
 player=gst_parse_launch(pipeline,&error);
 g_free(pipeline);
 if(!player||error){
  g_printerr("HC_VIDEO_DIAGNOSTIC pipeline=%s\n",error?error->message:"missing pipeline");
  g_clear_error(&error);
  return FALSE;
 }
 GstElement *source=gst_bin_get_by_name(GST_BIN(player),"source");g_object_set(source,"location",uri,NULL);gst_object_unref(source);
 if(hls)GST_OBJECT_FLAG_SET(player,GST_BIN_FLAG_STREAMS_AWARE);
 video_output=gst_bin_get_by_name(GST_BIN(player),"frames");g_object_set(video_output,"socket-path",socket_path,"ts-offset",audio_delay,NULL);
 GstPad *pad=gst_element_get_static_pad(video_output,"sink");gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_QUERY_DOWNSTREAM,allocation,NULL,NULL);gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_BUFFER|GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM,output_sample,&video_samples,NULL);gst_object_unref(pad);
 GstElement *parser=gst_bin_get_by_name(GST_BIN(player),"parser");pad=gst_element_get_static_pad(parser,"src");gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_BUFFER|GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM,encoded_stream,GINT_TO_POINTER(VIDEO_SEEK),NULL);gst_object_unref(pad);gst_object_unref(parser);
 GstElement *audio=gst_bin_get_by_name(GST_BIN(player),"audioinput");pad=gst_element_get_static_pad(audio,"src");gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_BUFFER|GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM,encoded_stream,GINT_TO_POINTER(AUDIO_SEEK),NULL);gst_object_unref(pad);gst_object_unref(audio);
 GstElement *pcm=gst_bin_get_by_name(GST_BIN(player),"pcm");pad=gst_element_get_static_pad(pcm,"sink");gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_BUFFER|GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM,output_sample,&audio_samples,NULL);gst_object_unref(pad);gst_object_unref(pcm);
 GstBus *messages=gst_element_get_bus(player);bus_watch=gst_bus_add_watch(messages,bus,NULL);gst_object_unref(messages);
 return gst_element_set_state(player,playing?GST_STATE_PLAYING:GST_STATE_PAUSED)!=GST_STATE_CHANGE_FAILURE;
}
static GstPad *demux_video_pad(void){
 GstElement *demux=gst_bin_get_by_name(GST_BIN(player),"demux");
 GstPad *pad=gst_element_get_static_pad(demux,hls?"video_00":"video_0");
 gst_object_unref(demux);
 return pad;
}
static gboolean initial_seek(gpointer data){
 if(GPOINTER_TO_INT(data)!=g_atomic_int_get(&generation)||!(g_atomic_int_get(&preparing)&VIDEO_SEEK))
  return G_SOURCE_REMOVE;
 // Flush upstream of the new decoder before giving it any encoded frames.
 g_atomic_int_set(&seek_sent,VIDEO_SEEK|AUDIO_SEEK);
 GstPad *pad=demux_video_pad();
 GstSeekFlags flags=GST_SEEK_FLAG_FLUSH|(hls?GST_SEEK_FLAG_KEY_UNIT|GST_SEEK_FLAG_SNAP_BEFORE:GST_SEEK_FLAG_ACCURATE);
 gboolean accepted=pad&&gst_pad_send_event(pad,gst_event_new_seek(1.0,GST_FORMAT_TIME,flags,GST_SEEK_TYPE_SET,seek_target*GST_SECOND,GST_SEEK_TYPE_NONE,GST_CLOCK_TIME_NONE));
 if(pad)gst_object_unref(pad);
 if(!accepted)fail("seek_unavailable");
 return G_SOURCE_REMOVE;
}
static gboolean build_audio(void){
 GError *error=NULL;
 const char *demux=hls?"application/x-hls ! hlsdemux2 name=demux demux.audio_00 ! queue ! aacparse ! avdec_aac"
  :video_source?"qtdemux name=demux demux.audio_0 ! queue ! decodebin":"queue2 ! decodebin";
 gchar *pipeline=g_strconcat("souphttpsrc name=source automatic-redirect=false timeout=6 ! ",demux,
  " ! "
  "audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate=48000,channels=2,layout=interleaved ! "
  "fdsink name=pcm fd=1 enable-last-sample=false sync=true",NULL);
 player=gst_parse_launch(pipeline,&error);
 g_free(pipeline);
 if(!player||error){
  g_clear_error(&error);
  return FALSE;
 }
 GstElement *source=gst_bin_get_by_name(GST_BIN(player),"source");
 g_object_set(source,"location",uri,NULL);
 gst_object_unref(source);
 if(hls)GST_OBJECT_FLAG_SET(player,GST_BIN_FLAG_STREAMS_AWARE);
 GstElement *pcm=gst_bin_get_by_name(GST_BIN(player),"pcm");
 GstPad *pad=gst_element_get_static_pad(pcm,"sink");
 gst_pad_add_probe(pad,GST_PAD_PROBE_TYPE_BUFFER|GST_PAD_PROBE_TYPE_EVENT_DOWNSTREAM|
                       GST_PAD_PROBE_TYPE_EVENT_FLUSH,output_sample,&audio_samples,NULL);
 gst_object_unref(pad);
 gst_object_unref(pcm);
 GstBus *messages=gst_element_get_bus(player);
 bus_watch=gst_bus_add_watch(messages,bus,NULL);
 gst_object_unref(messages);
 started=last_output=g_get_monotonic_time();
 return gst_element_set_state(player,playing&&!audio_pending?GST_STATE_PLAYING:GST_STATE_PAUSED)!=GST_STATE_CHANGE_FAILURE;
}
static void audio_seek(gint64 target){
 seek_target=target;
 g_atomic_int_set(&audio_seek_phase,AUDIO_WAIT_FLUSH);
 g_atomic_int_set(&audio_buffers,0);
 started=g_get_monotonic_time();
 if(!gst_element_seek_simple(player,GST_FORMAT_TIME,GST_SEEK_FLAG_FLUSH|GST_SEEK_FLAG_ACCURATE,target*GST_SECOND)){
  fail("seek_unavailable");
 }
}
static gboolean can_seek(void){
 GstPad *pad=audio_only?NULL:demux_video_pad();
 GstQuery *query=gst_query_new_seeking(GST_FORMAT_TIME);
 gboolean supported=FALSE;
 if(audio_only?gst_element_query(player,query):(pad&&gst_pad_query(pad,query)))gst_query_parse_seeking(query,NULL,&supported,NULL,NULL);
 gst_query_unref(query);
 if(pad)gst_object_unref(pad);
 return supported;
}
static gboolean status(gpointer data){
 (void)data;if(!player)return G_SOURCE_CONTINUE;
 GstState current=GST_STATE_NULL,pending=GST_STATE_VOID_PENDING;
 gst_element_get_state(player,&current,&pending,0);
 if(audio_only&&audio_pending&&current>=GST_STATE_PAUSED){
  audio_pending=FALSE;
  audio_seek(seek_target);
  if(playing)gst_element_set_state(player,GST_STATE_PLAYING);
 }
 gint64 position=0,duration=0;gst_element_query_position(player,GST_FORMAT_TIME,&position);gst_element_query_duration(player,GST_FORMAT_TIME,&duration);
 gint audio=g_atomic_int_get(&audio_buffers);
 gint video=audio_only?audio:g_atomic_int_get(&frames);
 gint64 now=g_get_monotonic_time();
 if(video!=old_video||audio!=old_audio){old_video=video;old_audio=audio;last_output=now;}
 if(playing&&video>0&&duration>0&&position>=duration-50*GST_MSECOND&&now-last_output>G_USEC_PER_SEC)ended();
 if (playing && video == 0 && now - started > 12 * G_USEC_PER_SEC) {
  fail("first_frame_timeout");
  return G_SOURCE_CONTINUE;
 }
 if (video == 0) position = seek_target * GST_SECOND;
 gboolean busy=audio_only?(audio_pending||g_atomic_int_get(&audio_seek_phase)!=AUDIO_SEGMENT_READY||
                           pending!=GST_STATE_VOID_PENDING||(seek_target>0&&audio==0)):
                           (g_atomic_int_get(&preparing)&VIDEO_SEEK)!=0;
 if(seekable<0&&video>0&&!busy)seekable=can_seek();
 g_printerr("HC_VIDEO {\"playing\":%s,\"position\":%" G_GINT64_FORMAT ",\"duration\":%" G_GINT64_FORMAT ",\"gst_state\":%d,\"pending_state\":%d,\"frames\":%d,\"audio_buffers\":%d,\"seek\":%u,\"seekable\":%s,\"preparing\":%s,\"audio_only\":%s}\n",playing?"true":"false",MAX((gint64)0,position/GST_SECOND),MAX((gint64)0,duration/GST_SECOND),current,pending,video,audio,seek_number,seekable>0?"true":"false",busy?"true":"false",audio_only?"true":"false");
 return G_SOURCE_CONTINUE;
}
static void switch_mode(gboolean audio,gint64 target){
 if(!video_source||audio_only==audio)return;
 if(target<0){
  gint64 position=0;
  if(!gst_element_query_position(player,GST_FORMAT_TIME,&position)||position<0)
   position=seek_target*GST_SECOND;
  target=CLAMP(position/GST_SECOND,0,604800);
 }
 seek_number++;
 if(!audio){
  audio_only=FALSE;
  audio_pending=FALSE;
  if(!build_pipeline(target))fail("mode_unavailable");
  return;
 }
 g_atomic_int_inc(&generation);
 destroy_pipeline();
 audio_only=TRUE;
 seek_target=target;
 audio_pending=target>0;
 seekable=-1;
 g_atomic_int_set(&audio_seek_phase,AUDIO_SEGMENT_READY);
 g_atomic_int_set(&audio_buffers,0);
 audio_samples.drop_before=GST_CLOCK_TIME_NONE;
 old_video=old_audio=0;
 if(!build_audio())fail("mode_unavailable");
}
static gboolean stop(gpointer data){(void)data;g_main_loop_quit(loop);return G_SOURCE_REMOVE;}
static gboolean command(GIOChannel *channel,GIOCondition condition,gpointer data){
 (void)data;if(condition&(G_IO_HUP|G_IO_ERR)){g_main_loop_quit(loop);return G_SOURCE_REMOVE;}
 gchar *line=NULL;gsize n=0;GError *error=NULL;GIOStatus code=g_io_channel_read_line(channel,&line,&n,NULL,&error);
 if(code==G_IO_STATUS_EOF){g_main_loop_quit(loop);return G_SOURCE_REMOVE;}
 if(code==G_IO_STATUS_NORMAL&&n<64){
  g_strstrip(line);
  if (!strcmp(line, "PLAY")) {
   if (!playing) started = g_get_monotonic_time();
   playing = TRUE;
   if(!audio_pending)gst_element_set_state(player, GST_STATE_PLAYING);
  } else if (!strcmp(line, "PAUSE")) {
   playing = FALSE;
   gst_element_set_state(player, GST_STATE_PAUSED);
  } else if (!strcmp(line, "QUIT")) {
   g_main_loop_quit(loop);
  } else if (g_str_has_prefix(line,"MODE AUDIO ")||g_str_has_prefix(line,"MODE VIDEO ")) {
   char *end;
   long target=strtol(line+11,&end,10);
   if(end!=line+11&&!*end&&target>=-1&&target<=604800)
    switch_mode(line[5]=='A',target);
  } else if (g_str_has_prefix(line, "SEEK ")) {
   char *end;
   long seconds = strtol(line + 5, &end, 10);
   if (end != line + 5 && !*end && seconds >= 0 && seconds <= 604800) {
    gint64 duration = 0;
    gst_element_query_duration(player, GST_FORMAT_TIME, &duration);
    seek_number++;
    if (duration > 0 && (gint64)seconds * GST_SECOND >= duration) {
     ended();
    } else if (audio_only) {
     audio_seek(seconds);
    } else if (!build_pipeline(seconds)) {
     fail("seek_unavailable");
    }
   }
  } else if (g_str_has_prefix(line, "DELAY ")) {
   char *end;
   long delay = strtol(line + 6, &end, 10);
   if (end != line + 6 && !*end && delay >= 0 && delay <= 300) {
    audio_delay = delay * GST_MSECOND;
    if(video_output)g_object_set(video_output, "ts-offset", audio_delay, NULL);
   }
  }
 }
 g_clear_error(&error);g_free(line);return G_SOURCE_CONTINUE;
}
static gboolean valid_uri(const char *value){
 GUri *parsed=g_uri_parse(value,G_URI_FLAGS_NONE,NULL);
 gboolean valid=parsed&&g_uri_get_scheme(parsed)&&g_uri_get_host(parsed)&&!g_uri_get_userinfo(parsed)
  &&(g_str_equal(g_uri_get_scheme(parsed),"http")||g_str_equal(g_uri_get_scheme(parsed),"https"));
 if(parsed)g_uri_unref(parsed);
 return valid;
}
int main(int argc,char **argv){
 signal(SIGPIPE,SIG_IGN);setvbuf(stdin,NULL,_IONBF,0);gst_init(NULL,NULL);
 if(argc==2&&!strcmp(argv[1],"--check-audio"))return audio_factories()?0:2;
 if (argc == 2 && !strcmp(argv[1], "--check")) {
  if (!factories()) return 2;
  GstElement *sink = gst_element_factory_make("unixfdsink", NULL);
  gboolean supported = sink && g_object_class_find_property(G_OBJECT_GET_CLASS(sink), "wait-for-connection");
  if (sink) gst_object_unref(sink);
  if (!supported) g_printerr("HC_VIDEO {\"error\":\"missing_component\"}\n");
  return supported ? 0 : 2;
 }
 if(argc!=2)return 2;
 if(!fgets(uri,sizeof(uri),stdin))return 2;
 if(!strchr(uri,'\n'))return 2;
 uri[strcspn(uri,"\r\n")]=0;
 if(g_str_has_prefix(uri,"AUDIO ")||g_str_has_prefix(uri,"AUDIO_VIDEO ")){
  if(!audio_factories())return 2;
  video_source=g_str_has_prefix(uri,"AUDIO_VIDEO ");
  const char *start=uri+(video_source?12:6);
  char *end;
  long seconds=strtol(start,&end,10);
  if(end==start||*end!=' '||seconds<0||seconds>604800)return 2;
  memmove(uri,end+1,strlen(end+1)+1);
  audio_only=TRUE;
  audio_pending=seconds>0;
  seek_target=seconds;
 }else{
  video_source=TRUE;
  if(!factories())return 2;
  if(g_str_has_prefix(uri,"VIDEO ")){
   char *end;
   long seconds=strtol(uri+6,&end,10);
   if(end==uri+6||*end!=' '||seconds<0||seconds>604800)return 2;
   memmove(uri,end+1,strlen(end+1)+1);
   seek_target=seconds;
  }
 }
 if(g_str_has_prefix(uri,"HLS ")){
  memmove(uri,uri+4,strlen(uri+4)+1);
  hls=TRUE;
  const char *required[]={"hlsdemux2","aacparse","avdec_aac",NULL};
  for(int i=0;required[i];i++){
   GstElementFactory *factory=gst_element_factory_find(required[i]);
   if(!factory){g_printerr("HC_VIDEO {\"error\":\"missing_hls\"}\n");return 2;}
   gst_object_unref(factory);
  }
  if(!g_str_has_prefix(uri,"http://127.0.0.1:"))return 2;
 }
 if(!valid_uri(uri))return 2;
 socket_path=argv[1];loop=g_main_loop_new(NULL,FALSE);
 if(!(audio_only?build_audio():build_pipeline(seek_target))){destroy_pipeline();g_printerr("HC_VIDEO {\"error\":\"pipeline_setup\"}\n");return 2;}
 GIOChannel *input=g_io_channel_unix_new(0);g_io_channel_set_flags(input,G_IO_FLAG_NONBLOCK,NULL);guint commands=g_io_add_watch(input,G_IO_IN|G_IO_HUP|G_IO_ERR,command,NULL);
 guint progress=g_timeout_add(250,status,NULL),term=g_unix_signal_add(SIGTERM,stop,NULL),interrupt=g_unix_signal_add(SIGINT,stop,NULL);
 g_main_loop_run(loop);destroy_pipeline();g_source_remove(commands);g_source_remove(progress);g_source_remove(term);g_source_remove(interrupt);g_io_channel_unref(input);g_main_loop_unref(loop);memset(uri,0,sizeof(uri));return result;
}
