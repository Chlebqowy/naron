#ifndef NARON_BWRAP_SECCOMP_H
#define NARON_BWRAP_SECCOMP_H

#include <stdbool.h>

/* Install network-blocking filter (allows AF_UNIX socketpair only). */
int seccomp_install_network_filter(void);

/* Install filesystem/escape filter and return the seccomp notification listener fd. */
int seccomp_install_fs_listener(bool codex);

#endif
