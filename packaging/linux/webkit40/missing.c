/* Functions that the window needs and that Rocky Linux 8 does not have. */
#include <libsoup/soup.h>

/* libsoup 3, over libsoup 2.4. The type counts its references in both
 * versions. 2.4 only says so through the boxed type. */
gpointer soup_message_headers_ref(gpointer headers) {
  return g_boxed_copy(soup_message_headers_get_type(), headers);
}

void soup_message_headers_unref(gpointer headers) {
  soup_message_headers_free(headers);
}

/* GLib 2.66. The name is part of the interface. */
GQuark g_uri_error_quark(void) {
  return g_quark_from_static_string("g-uri-quark");
}
