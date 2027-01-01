package ai.popcorn.popcorn_mobile

import android.app.job.*
import android.content.ComponentName
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.biometric.BiometricPrompt
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG
import io.flutter.embedding.android.FlutterFragmentActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.security.KeyStore
import javax.crypto.KeyGenerator
import javax.crypto.Mac

private const val channelName = "ai.popcorn/mobile"
private const val label = "popcorn/mobile/v1"
private var activeChannel: MethodChannel? = null

// The non-exportable StrongBox key derives a separate wrapping secret for
// each purpose. Root access requires a fresh authenticated operation.
private fun mac(root: Boolean): Mac {
    check(Build.VERSION.SDK_INT >= 28)
    val alias = if (root) "StrongBox/popcorn-root-v1" else "StrongBox/popcorn-v1"
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    val key = store.getKey(alias, null) ?: run {
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
            .setDigests(KeyProperties.DIGEST_SHA256)
            .setIsStrongBoxBacked(true)
            .setUnlockedDeviceRequired(true)
            .setUserAuthenticationRequired(root)
        if (root && Build.VERSION.SDK_INT >= 30) {
            spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        }
        KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, "AndroidKeyStore").run {
            init(spec.build())
            generateKey()
        }
    }
    return Mac.getInstance("HmacSHA256").apply { init(key) }
}

class MainActivity : FlutterFragmentActivity() {
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            runOnUiThread { activeChannel?.invokeMethod("networkChange", null) }
        }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val channel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, channelName)
        activeChannel = channel
        channel.setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "directory" -> result.success(noBackupFilesDir.absolutePath)
                    "delegation" -> result.success(mac(false).doFinal(label.toByteArray()))
                    "unlock" -> {
                        val crypto = BiometricPrompt.CryptoObject(mac(true))
                        val prompt = BiometricPrompt(this, object : BiometricPrompt.AuthenticationCallback() {
                            override fun onAuthenticationSucceeded(auth: BiometricPrompt.AuthenticationResult) {
                                try {
                                    result.success(auth.cryptoObject!!.mac!!.doFinal(label.toByteArray()))
                                } catch (_: Exception) {
                                    result.error("BIOMETRIC", "Unlock failed", null)
                                }
                            }
                            override fun onAuthenticationError(code: Int, message: CharSequence) {
                                result.error("BIOMETRIC", "Confirmation required", null)
                            }
                        })
                        val info = BiometricPrompt.PromptInfo.Builder()
                            .setTitle("Confirm Admin Device action")
                            .setSubtitle(call.arguments.toString().replace(Regex("([A-Z])"), " $1"))
                            .setAllowedAuthenticators(BIOMETRIC_STRONG)
                            .setNegativeButtonText("Cancel").build()
                        prompt.authenticate(info, crypto)
                    }
                    else -> result.notImplemented()
                }
            } catch (_: Exception) {
                result.error("KEYSTORE", "StrongBox unavailable", null)
            }
        }
        if (Build.VERSION.SDK_INT >= 28) {
            getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
            val task = JobInfo.Builder(42, ComponentName(this, RefreshJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                .setPeriodic(15 * 60 * 1000L).build()
            getSystemService(JobScheduler::class.java).schedule(task)
        }
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        if (Build.VERSION.SDK_INT >= 28) {
            getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(callback)
        }
        activeChannel?.setMethodCallHandler(null)
        activeChannel = null
        super.cleanUpFlutterEngine(flutterEngine)
    }
}

class RefreshJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        val channel = activeChannel ?: return false
        channel.invokeMethod("backgroundRefresh", null, object : MethodChannel.Result {
            override fun success(result: Any?) = jobFinished(params, false)
            override fun error(code: String, message: String?, details: Any?) = jobFinished(params, false)
            override fun notImplemented() = jobFinished(params, false)
        })
        return true
    }
    override fun onStopJob(params: JobParameters) = false
}
