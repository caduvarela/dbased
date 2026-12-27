# @NOTE: `ana` takes passwords and keys, `bob` only "keyboard-interactive" and `carl` may not
# forward. Penalties are off because the tests fail logins on purpose.
FROM debian:13
RUN apt-get update && apt-get install -y --no-install-recommends openssh-server \
 && mkdir -p /run/sshd && ssh-keygen -A \
 && for user in ana bob carl; do useradd -m $user && echo "$user:correct horse" | chpasswd; done
RUN printf '%s\n' \
 'PasswordAuthentication yes' \
 'KbdInteractiveAuthentication no' \
 'AuthorizedKeysFile /etc/ssh/test_keys' \
 'MaxSessions 2' \
 'MaxStartups 100' \
 'PerSourcePenalties no' \
 'Match User bob' \
 '    PasswordAuthentication no' \
 '    KbdInteractiveAuthentication yes' \
 'Match User carl' \
 '    AllowTcpForwarding no' \
 > /etc/ssh/sshd_config.d/00-test.conf
CMD ["/usr/sbin/sshd", "-D", "-e"]
