#!/bin/sh
# Installs a Linux package, starts what is in it, and sees whether it draws something and stays open. It
# changes the system, so run it in a container:
#
#   docker run --rm -v "$PWD:/here" -w /here debian:12 scripts/try-package.sh out/Altidumb.deb
#
#   scripts/try-package.sh Altidumb.deb [FILE [PICTURE.png]]
set -eu
package=$(realpath "$1")
root=$([ "$(id -u)" = 0 ] || echo sudo)

case $package in
*.deb)
    $root apt-get update -q
    $root apt-get install -qy "$package" xvfb imagemagick
    ;;
*.rpm)
    # As anybody would, which finds what it needs by itself.
    $root dnf install -qy "$package" xorg-x11-server-Xvfb ImageMagick
    ;;
*)
    echo "neither a .deb nor an .rpm: $package" >&2
    exit 1
    ;;
esac

Xvfb :9 -screen 0 1400x900x24 &
screen=$!
sleep 2
export DISPLAY=:9 GDK_BACKEND=x11
altidumb ${2:+"$2"} &
program=$!
picture=${3:-/tmp/altidumb.png}
# How many colours are on the screen. An empty window has few.
colours=0
seconds=0
while [ "$colours" -le 20 ]; do
    if [ $seconds -ge 120 ]; then
        echo "Nothing is drawn after $seconds seconds" >&2
        exit 1
    fi
    sleep 5
    seconds=$((seconds + 5))
    kill -0 $program || { echo "It closed by itself" >&2; exit 1; }
    import -window root "$picture"
    colours=$(identify -format %k "$picture")
done
echo "$colours colours on the screen after $seconds seconds"
# It has to stay open, too.
sleep 10
kill -0 $program || { echo "It closed by itself" >&2; exit 1; }
import -window root "$picture"
kill $program $screen
