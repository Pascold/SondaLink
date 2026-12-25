# FTP servers for the integration tests: vsftpd, ProFTPD and Pure-FTPd.
# The user `me` has the password `pw` and nothing worth protecting.
FROM alpine:3
RUN apk add --no-cache iproute2-tc openssl proftpd proftpd-mod_tls pure-ftpd vsftpd \
    && adduser -D me && echo "me:pw" | chpasswd \
    && mkdir -p /etc/ftp /run/proftpd /usr/share/empty /etc/ssl/private \
    && openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=ftp.test" \
        -keyout /etc/ftp/key.pem -out /etc/ftp/cert.pem \
    && cat /etc/ftp/key.pem /etc/ftp/cert.pem > /etc/ssl/private/pure-ftpd.pem \
    && chmod 600 /etc/ftp/key.pem /etc/ssl/private/pure-ftpd.pem
COPY vsftpd.conf proftpd.conf start /etc/ftp/
CMD ["sh", "/etc/ftp/start"]
