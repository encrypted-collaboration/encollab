#!/usr/bin/env sh
set -eu

# Install or upgrade encollab-server as a hardened systemd service.
# Usage:
#   sudo ./install-server.sh [--dns-names host1,host2] [--bind 0.0.0.0:8443] [--overwrite-unit]

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
BIN_SRC="${SCRIPT_DIR}/encollab-server"
UNIT_SRC="${SCRIPT_DIR}/encollab-server.service"
BIN_DST="/usr/local/bin/encollab-server"
UNIT_DST="/etc/systemd/system/encollab-server.service"
DATA_DIR="/var/lib/encollab"
SVC_USER="encollab"

DNS_NAMES="localhost,127.0.0.1"
BIND_ADDR="0.0.0.0:8443"
OVERWRITE_UNIT=0

while [ $# -gt 0 ]; do
  case "$1" in
    --dns-names)
      DNS_NAMES="$2"
      shift 2
      ;;
    --bind)
      BIND_ADDR="$2"
      shift 2
      ;;
    --overwrite-unit)
      OVERWRITE_UNIT=1
      shift
      ;;
    -h|--help)
      echo "Usage: sudo $0 [--dns-names host1,host2] [--bind 0.0.0.0:8443] [--overwrite-unit]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if [ "$(id -u)" -ne 0 ]; then
  echo "Please run as root (e.g., sudo $0 ...)." >&2
  exit 1
fi

if [ ! -f "$BIN_SRC" ]; then
  echo "Error: $BIN_SRC not found." >&2
  exit 1
fi

if ! command -v systemctl >/dev/null 2>&1; then
  echo "Error: systemctl not found. This script requires systemd." >&2
  exit 1
fi

# Create dedicated unprivileged user if missing
if ! id "$SVC_USER" >/dev/null 2>&1; then
  NOLOGIN=$(command -v nologin || echo "/usr/sbin/nologin")
  useradd --system --home "$DATA_DIR" --shell "$NOLOGIN" "$SVC_USER"
fi

# Stop existing service before replacing binary
if systemctl is-active --quiet encollab-server 2>/dev/null; then
  systemctl stop encollab-server
fi

install -m 0755 "$BIN_SRC" "$BIN_DST"
install -d -o "$SVC_USER" -g "$SVC_USER" -m 0700 "$DATA_DIR"

# Install systemd unit (preserve existing unit on upgrade unless --overwrite-unit is passed)
UNIT_WROTE=0
if [ ! -f "$UNIT_DST" ] || [ "$OVERWRITE_UNIT" -eq 1 ]; then
  PORT="${BIND_ADDR##*:}"
  if [ -f "$UNIT_SRC" ]; then
    cp "$UNIT_SRC" "$UNIT_DST"
  else
    echo "Error: $UNIT_SRC not found." >&2
    exit 1
  fi
  sed -i "s|--bind 0.0.0.0:8443|--bind ${BIND_ADDR}|" "$UNIT_DST"
  sed -i "s|--dns-names localhost,127.0.0.1|--dns-names ${DNS_NAMES}|" "$UNIT_DST"
  case "$PORT" in
    ''|*[!0-9]*) ;;
    *)
      if [ "$PORT" -lt 1024 ]; then
        sed -i "s|^CapabilityBoundingSet=$|CapabilityBoundingSet=CAP_NET_BIND_SERVICE\nAmbientCapabilities=CAP_NET_BIND_SERVICE|" "$UNIT_DST"
      fi
      ;;
  esac
  chmod 0644 "$UNIT_DST"
  UNIT_WROTE=1
else
  echo "Keeping existing $UNIT_DST (pass --overwrite-unit to replace)."
fi

systemctl daemon-reload
systemctl enable --now encollab-server

echo ""
echo "encollab-server installed and running!"
echo "  Service status: sudo systemctl status encollab-server"
echo "  Follow logs:    sudo journalctl -u encollab-server -f"
echo ""
echo "Create the initial Owner invite (run as '$SVC_USER' to keep file permissions intact):"
echo "  sudo -u $SVC_USER $BIN_DST admin --data-dir $DATA_DIR invite-create --role owner --uses 1"
if [ "$DNS_NAMES" = "localhost,127.0.0.1" ] && [ "$UNIT_WROTE" -eq 1 ]; then
  echo ""
  echo "Note: --dns-names is set to localhost,127.0.0.1. To add your server hostname/IP, edit:"
  echo "  $UNIT_DST"
fi
