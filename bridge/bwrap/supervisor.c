#define _GNU_SOURCE
#include "supervisor.h"
#include "fs.h"

#include <errno.h>
#include <linux/seccomp.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile sig_atomic_t g_forward_sig = 0;

static void on_forward_signal(int sig) {
    g_forward_sig = sig;
}

int supervisor_run(int listener, pid_t child_pid, const struct bwrap_config *cfg) {
    signal(SIGPIPE, SIG_IGN);

    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_forward_signal;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGHUP, &sa, NULL);

    pid_t self_pid = getpid();
    bool child_exited = false;
    int child_status = 0;

    while (true) {
        int sig = g_forward_sig;
        if (sig) {
            g_forward_sig = 0;
            if (!child_exited) {
                if (cfg->new_session) {
                    kill(-child_pid, sig);
                } else {
                    kill(child_pid, sig);
                }
            }
        }

        if (!child_exited) {
            pid_t w = waitpid(child_pid, &child_status, WNOHANG);
            if (w == child_pid) {
                child_exited = true;
                if (cfg->new_session) {
                    /* Match bwrap PID namespace teardown when PID 1 exits. */
                    kill(-child_pid, SIGKILL);
                }
            }
        }

        struct pollfd pfd = {
            .fd = listener,
            .events = POLLIN,
            .revents = 0,
        };
        int ready = poll(&pfd, 1, 50);
        if (ready < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (ready == 0) {
            if (child_exited) break;
            continue;
        }

        if (pfd.revents & POLLIN) {
            struct seccomp_notif req;
            memset(&req, 0, sizeof(req));
            if (ioctl(listener, SECCOMP_IOCTL_NOTIF_RECV, &req) < 0) {
                if (errno == EINTR || errno == ENOENT) continue;
                break;
            }
            if (fs_handle_notif(listener, self_pid, cfg, &req) < 0) {
                break;
            }
        }

        if (pfd.revents & (POLLHUP | POLLERR | POLLNVAL)) {
            break;
        }
    }

    if (!child_exited) {
        while (waitpid(child_pid, &child_status, 0) < 0) {
            if (errno != EINTR) {
                return 1;
            }
        }
    }

    if (WIFEXITED(child_status)) {
        return WEXITSTATUS(child_status);
    }
    if (WIFSIGNALED(child_status)) {
        return 128 + WTERMSIG(child_status);
    }
    return 1;
}
