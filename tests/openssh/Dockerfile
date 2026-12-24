# An OpenSSH server for the integration tests. The user `me` has the
# password `pw`, a key and nothing worth protecting.
# The programs are for trying the terminal by hand.
FROM alpine:3
RUN apk add --no-cache openssh-server-pam linux-pam \
        bash htop iproute2-tc mc ncurses tmux vim \
    && adduser -D me && echo "me:pw" | chpasswd \
    && ssh-keygen -q -A
COPY pam /etc/pam.d/sshd
COPY sshd_config /etc/ssh/sshd_config
COPY authorized_keys /etc/ssh/authorized_keys
CMD ["/usr/sbin/sshd.pam", "-D", "-e"]
