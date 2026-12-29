# L'avvio di Android al posto di `init`: i servizi uno per uno, poi zygote. Gli zygote socket (fd 8 e 9) li dà chi avvia (`Session::listen_at`).
# Sul banco: SCRIPT=android/avvio.sh LIMITE=600 PAGINE=786432 ANDROID=<system.img> cargo test --release --test linux android -- --ignored --nocapture
export XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-0
mkdir -p /data/dalvik-cache/x86_64
/system/bin/servicemanager &
# L'audio di Waydroid è a 32 bit: la libreria a 64 bit si carica dentro `audioserver` (passthrough).
sed -i '/<name>android.hardware.audio/{n;s/.*/<transport arch="32+64">passthrough<\/transport>/}' /vendor/etc/vintf/manifest.xml
/system/bin/hwservicemanager &
/vendor/bin/vndservicemanager /dev/vndbinder &
/system/bin/sleep 2
/system/bin/installd &
/system/bin/idmap2d &
mkdir -p /data/misc/keystore /data/misc/gatekeeper
/system/bin/keystore2 /data/misc/keystore &
/system/bin/gatekeeperd /data/misc/gatekeeper &
/system/bin/gpuservice &
/system/bin/audioserver &
# Il nostro `netd` (android/Netd.java).
CLASSPATH=/netd.dex /system/bin/app_process /system/bin Netd &
/system/bin/vold --blkid_context=u:r:blkid:s0 --blkid_untrusted_context=u:r:blkid_untrusted:s0 --fsck_context=u:r:fsck:s0 --fsck_untrusted_context=u:r:fsck_untrusted:s0 &
/system/bin/hw/vendor.waydroid.task@1.0-service &
/system/bin/hw/android.system.suspend@1.0-service &
for s in /vendor/bin/hw/*allocator@2* /vendor/bin/hw/*memtrack* /vendor/bin/hw/*power@* /vendor/bin/hw/*health* /vendor/bin/hw/*gatekeeper* /vendor/bin/hw/*keymaster* /vendor/bin/hw/*light* /vendor/bin/hw/*sensors* /vendor/bin/hw/*vibrator* /vendor/bin/hw/*allocator@4* /vendor/bin/hw/*configstore*; do $s & done
/system/bin/sleep 3
/vendor/bin/hw/android.hardware.graphics.composer@2.1-service &
/system/bin/sleep 6
/system/bin/surfaceflinger &
/system/bin/sleep 5
export ANDROID_SOCKET_zygote=9 ANDROID_SOCKET_usap_pool_primary=8
/system/bin/app_process64 -Xzygote /system/bin --zygote --start-system-server --socket-name=zygote </dev/null >/dev/null 2>&1
