// Al posto di `netd`, che vuole eBPF e iptables di Linux: la rete delle app la fa già il cuscinetto, qui basta rispondere "fatto".
// `netd.dex`: `javac --release 8` contro le classi di Android, poi `dalvik-exchange --dex`.
public class Netd extends android.os.Binder {
    @Override
    protected boolean onTransact(int code, android.os.Parcel data, android.os.Parcel reply, int flags) throws android.os.RemoteException {
        if (code > 0xffffff) return super.onTransact(code, data, reply, flags); // nome dell'interfaccia e simili
        reply.writeNoException();
        reply.writeInt(code == 1 ? 1 : 0); // 1 è `isAlive`
        return true;
    }

    public static void main(String[] args) {
        android.os.Looper.prepare();
        // `netd` offre anche il risolutore dei nomi.
        for (String s : new String[] {"netd", "dnsresolver"}) android.os.ServiceManager.addService(s, new Netd());
        android.os.Looper.loop();
    }
}
