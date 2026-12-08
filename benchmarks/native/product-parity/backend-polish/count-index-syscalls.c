/* Count the filtered syscall entries of one benchmark process. */
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <signal.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/prctl.h>
#include <sys/ptrace.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define WATCH(syscall, number) \
    BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_##syscall, 0, 1), \
    BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_TRACE | (number))

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    pid_t child = fork();
    if (child == 0) {
        if (ptrace(PTRACE_TRACEME, 0, NULL, NULL) < 0) _exit(2);
        raise(SIGSTOP);
        struct sock_filter filters[] = {
            BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
            WATCH(fsync, 0), WATCH(fdatasync, 1), WATCH(openat, 2),
            WATCH(unlink, 3), WATCH(unlinkat, 4),
            BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
        };
        struct sock_fprog program = {
            .len = sizeof(filters) / sizeof(filters[0]),
            .filter = filters,
        };
        if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ||
            prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &program)) {
            perror("seccomp");
            _exit(2);
        }
        execv(argv[1], &argv[1]);
        perror("execv");
        _exit(2);
    }
    int status, signal_to_deliver = 0;
    unsigned long counts[5] = {0};
    if (child < 0 || waitpid(child, &status, 0) != child ||
        ptrace(PTRACE_SETOPTIONS, child, NULL, PTRACE_O_EXITKILL | PTRACE_O_TRACESECCOMP) < 0) {
        perror("setup ptrace");
        return 2;
    }
    do {
        if (ptrace(PTRACE_CONT, child, NULL, signal_to_deliver) < 0 ||
            waitpid(child, &status, 0) != child) {
            perror("ptrace");
            return 2;
        }
        signal_to_deliver = 0;
        if ((status >> 16) == PTRACE_EVENT_SECCOMP) {
            unsigned long syscall;
            if (ptrace(PTRACE_GETEVENTMSG, child, NULL, &syscall) < 0 || syscall >= 5) {
                perror("ptrace syscall");
                return 2;
            }
            counts[syscall]++;
        } else if (WIFSTOPPED(status) && WSTOPSIG(status) != SIGTRAP) {
            signal_to_deliver = WSTOPSIG(status);
        }
    } while (WIFSTOPPED(status));
    if (!WIFEXITED(status) || WEXITSTATUS(status)) return 2;
    const char *names[] = {"fsync", "fdatasync", "openat", "unlink", "unlinkat"};
    for (int i = 0; i < 5; ++i) printf("%s %lu\n", names[i], counts[i]);
    return 0;
}
