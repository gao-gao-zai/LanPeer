package com.gaozai.lanpeer
import android.app.Activity
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class DocumentArgs { lateinit var uri: String }

@InvokeArg
class PreviewArgs { lateinit var uris: Array<String> }

@TauriPlugin
class LanPeerDocumentsPlugin(private val activity: Activity) : Plugin(activity) {
    // Query only display metadata, never open a stream or expose a content URI.
    // A provider can be slow or offline, so keep the picker and WebView responsive.
    @Command
    fun previewDocuments(invoke: Invoke) {
        val args = invoke.parseArgs(PreviewArgs::class.java)
        val resolver = activity.contentResolver
        kotlin.concurrent.thread(name = "LanPeer-document-names") {
            val names = org.json.JSONArray()
            for (raw in args.uris) {
                val name = try {
                    val uri = Uri.parse(raw)
                    require(uri.scheme == "content")
                    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    }
                } catch (_: Exception) {
                    null
                }
                names.put(name?.take(256).orEmpty())
            }
            val result = JSObject()
            result.put("names", names)
            invoke.resolve(result)
        }
    }

    @Command
    fun openDocument(invoke: Invoke) {
        val args = invoke.parseArgs(DocumentArgs::class.java)
        try {
            val uri = Uri.parse(args.uri)
            require(uri.scheme == "content")
            // System picker grants this application access to the selected URI.
            // The provider's declared size is not trusted: Rust streams and checks it.
            val resolver = activity.contentResolver
            require(resolver.getType(uri) != "vnd.android.document/directory") { "Android 文件夹选择暂未支持" }
            val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
            require(!name.isNullOrBlank()) { "无法读取文件原始名称，请选择普通文档" }
            val descriptor = resolver.openFileDescriptor(uri, "r") ?: error("无法打开所选文档")
            val fd = descriptor.detachFd()
            try {
                val result = JSObject()
                result.put("fd", fd)
                result.put("name", name)
                invoke.resolve(result)
            } catch (e: Exception) {
                ParcelFileDescriptor.adoptFd(fd).close()
                throw e
            }
        } catch (e: Exception) {
            // Don't expose full document URIs or provider details in application errors.
            invoke.reject("无法读取系统选择的文件；请检查文档访问权限、类型及本地可用性。")
        }
    }

    @Command
    fun saveDocument(invoke: Invoke) {
        val args = invoke.parseArgs(DocumentArgs::class.java)
        try {
            val uri = Uri.parse(args.uri)
            require(uri.scheme == "content")
            // The user explicitly selects a new document with ACTION_CREATE_DOCUMENT.
            val descriptor = activity.contentResolver.openFileDescriptor(uri, "wt") ?: error("无法打开保存位置")
            val fd = descriptor.detachFd()
            try {
                val result = JSObject()
                result.put("fd", fd)
                invoke.resolve(result)
            } catch (e: Exception) {
                ParcelFileDescriptor.adoptFd(fd).close()
                throw e
            }
        } catch (e: Exception) {
            invoke.reject("无法写入系统选择的保存位置。")
        }
    }
}
