#!/bin/sh
# Server SSH sekali pakai untuk `cargo test --test ssh -- --ignored`.
set -e
D=${TMPDIR:-/tmp}/tempest-test; mkdir -p "$D"; chmod 700 "$D"
case "$1" in
  stop) podman rm -f tempest-sshd >/dev/null 2>&1 || true; rm -rf "$D"; exit 0 ;;
esac
[ -f "$D/key.pem" ] || ssh-keygen -q -t ed25519 -N '' -f "$D/key.pem"
# Key ini tidak didaftarkan di server; yang dipercaya hanya CA penanda tangannya.
[ -f "$D/ca" ] || { ssh-keygen -q -t ed25519 -N '' -f "$D/ca"; ssh-keygen -q -t ed25519 -N '' -f "$D/signed.pem"; mv "$D/signed.pem.pub" "$D/signed.pub"; ssh-keygen -q -s "$D/ca" -I tes -n tester -V -1h:+52w "$D/signed.pub"; }
# RSA 4096 dengan passphrase: lebih besar dari batas satu entri Windows Credential Manager.
[ -f "$D/rsa.pem" ] || ssh-keygen -q -t rsa -b 4096 -N 'buka pintu' -f "$D/rsa.pem"
printf 'Host *\n  UserKnownHostsFile %s/known_hosts\n  GlobalKnownHostsFile /dev/null\n' "$D" > "$D/config"
podman rm -f tempest-sshd >/dev/null 2>&1 || true
# Container baru punya host key baru.
rm -f "$D/known_hosts"
podman run -d --name tempest-sshd -p 127.0.0.1:22022:2222 -e USER_NAME=tester -e USER_PASSWORD='rahasia 123' \
  -e PASSWORD_ACCESS=true -e PUBLIC_KEY="$(cat "$D/key.pem.pub")" docker.io/linuxserver/openssh-server:latest >/dev/null
for _ in $(seq 40); do ssh-keyscan -T 1 -p 22022 127.0.0.1 2>/dev/null | grep -q ssh && { { echo "cert-authority $(cat "$D/ca.pub")"; cat "$D/rsa.pem.pub"; } | podman exec -i tempest-sshd sh -c "cat >> /config/.ssh/authorized_keys"; echo "$D"; exit 0; }; sleep 0.5; done
echo "server tes tidak menyala" >&2; exit 1
