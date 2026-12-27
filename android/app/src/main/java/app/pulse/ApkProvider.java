package app.pulse;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;

/**
 * Hands a downloaded update (files/updates/<name>.apk) to Android's installer, read-only, for the
 * one install it was granted to, and a shared picture (files/pictures/<name>.png) to the app chosen in
 * the share sheet. Nothing else is reachable through it.
 */
public class ApkProvider extends ContentProvider {
    static final String AUTHORITY = "app.pulse.updates";
    static final String PICTURES = "pictures";

    @Override public boolean onCreate() { return true; }

    private File file(Uri uri) {
        String name = uri.getLastPathSegment();
        if (name == null || name.contains("/") || name.startsWith(".")) return null;
        String dir = name.endsWith(".apk") ? "updates" : name.endsWith(".png") ? PICTURES : null;
        return dir == null ? null : new File(new File(getContext().getFilesDir(), dir), name);
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        File f = file(uri);
        if (f == null) throw new FileNotFoundException("not an update or a picture");
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public String getType(Uri uri) {
        return String.valueOf(uri.getLastPathSegment()).endsWith(".png") ? "image/png" : "application/vnd.android.package-archive";
    }
    /** Apps that receive a picture ask for its name and size. */
    @Override public Cursor query(Uri u, String[] p, String s, String[] a, String o) {
        File f = file(u);
        if (f == null) return null;
        MatrixCursor c = new MatrixCursor(new String[] { OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE });
        c.addRow(new Object[] { f.getName(), f.length() });
        return c;
    }
    @Override public Uri insert(Uri u, ContentValues v) { return null; }
    @Override public int delete(Uri u, String s, String[] a) { return 0; }
    @Override public int update(Uri u, ContentValues v, String s, String[] a) { return 0; }
}
