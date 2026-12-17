/* gst-libav calls this function of GStreamer's pbutils library only to map
 * AAC, a decoder this build leaves out, so it never runs. Defining it here
 * leaves the plugin bound only to libraries Wine's winegstreamer.so loads
 * (GLib, GObject, and GStreamer's core, base, video and audio libraries);
 * pbutils is not among them. The plugin does not export it. */
#include <gst/gst.h>

gboolean
gst_codec_utils_aac_caps_set_level_and_profile (GstCaps * caps,
    const guint8 * audio_config, guint len)
{
  (void) caps;
  (void) audio_config;
  (void) len;
  return FALSE;
}
