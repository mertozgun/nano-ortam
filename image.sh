#!/bin/sh
set -eu
build=20261209-2687
case $(uname -m) in
  x86_64) arch=amd64; hash=5edd7292735159fc16780bd3a4316e35a3efd1cfd0bf4f8696ebb59142c764d793a4b274bbae704c7cf63b8de8dc8bff03ac8ec2c4f6e1d5e7bd0d13607afb9b ;;
  arm64|aarch64) arch=arm64; hash=ecb250c842fa90a6053f0c7c6967e114337b49cd293d5cca2bf2ae2944de706b18d7f2f32f7b8ed54fb73357c14609c8dea4314f5a0c79b5cf6835bcf72a4911 ;;
  *) echo "Unsupported CPU" >&2; exit 1 ;;
esac
verify() {
  printf '%s  %s\n' "$hash" "$1" | shasum -a 512 -c -
}
umask 077
if [ -e debian.qcow2 ]; then
  echo 'debian.qcow2 already exists. Use a fresh directory to build another image.' >&2
  exit 1
fi
dir=$(mktemp -d .debian.XXXXXXXX)
trap 'rm -rf "$dir"' EXIT
(
  cd "$dir"
  curl -fL --retry 2 -o disk "https://cloud.debian.org/images/cloud/trixie/$build/debian-13-genericcloud-$arch-$build.qcow2"
  verify disk
  qemu-img resize -f qcow2 disk 64G
  printf 'instance-id: prepare\nlocal-hostname: ortam\n' > meta-data
  cat > user-data <<'GUEST'
#!/bin/sh
set -eu
mount -o remount,init_itable=0 /
while :; do
  tables=$(LC_ALL=C dumpe2fs /dev/vda1)
  printf '%s\n' "$tables" | awk '
    /^Group [0-9]+:/ { groups++; if (!/ITABLE_ZEROED/) pending++ }
    END { exit !groups || pending }
  ' && break
  sleep 1
  sync
done
loginctl enable-linger debian
mkdir -p /etc/systemd/system/ssh.service.d
cat >/etc/systemd/system/ssh.service.d/ortam.conf <<'UNIT'
[Unit]
Requires=dev-vdb.device
After=dev-vdb.device
[Service]
ExecStartPre=
ExecStartPre=/usr/local/sbin/ortam-login
ExecStartPre=/usr/sbin/sshd -t
UNIT
printf 'HostKey /run/ortam-host\nAuthorizedKeysFile /run/ortam.pub\n' >/etc/ssh/sshd_config.d/00-ortam.conf
cat >/usr/local/sbin/ortam-login <<'LOGIN'
#!/bin/sh
set -eu
test ! -e /run/ortam-ready || exit 0
umask 077
mkdir -p /run/ortam/seed
mount -t iso9660 -o ro,nosuid,nodev,noexec /dev/vdb /run/ortam/seed
trap 'umount /run/ortam/seed' EXIT
install -m 600 /run/ortam/seed/host /run/ortam-host
install -m 644 /run/ortam/seed/client.pub /run/ortam.pub
install -m 644 /run/ortam/seed/session /run/ortam-id
touch /run/ortam-ready
LOGIN
chmod 755 /usr/local/sbin/ortam-login
systemctl mask sshd-keygen.service
touch /etc/cloud/cloud-init.disabled
systemd-run --no-block --property=After=cloud-final.service sh -ec '
  cloud-init clean --logs --seed
  systemctl stop systemd-random-seed
  rm -f /etc/ssh/ssh_host_* /var/lib/systemd/random-seed
  truncate -s 0 /etc/machine-id
  sync
  printf "\nORTAM_PREPARED\n" >/dev/console
  systemctl poweroff'
GUEST
  genisoimage -quiet -o config.iso -V cidata -J -r meta-data user-data
  case "$arch" in
    amd64) set -- qemu-system-x86_64 ;;
    arm64) set -- qemu-system-aarch64 -machine virt -bios edk2-aarch64-code.fd ;;
  esac
  echo "Preparing Debian for Ortam..."
  timeout -k 10 180 "$@" -accel kvm -cpu host -smp 2 -m 1024 -no-reboot -display none \
    -serial file:boot.log -nic user,restrict=on,model=virtio-net-pci \
    -drive file=disk,format=qcow2,if=virtio,detect-zeroes=unmap,discard=unmap -drive file=config.iso,format=raw,if=virtio,readonly=on
  grep -q "^ORTAM_PREPARED" boot.log || { tail -30 boot.log >&2; exit 1; }
  chmod 400 disk
  ln -T disk ../debian.qcow2
)
