package ai.popcorn.popcorn_mobile

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG
import androidx.biometric.BiometricPrompt
import io.flutter.embedding.android.FlutterFragmentActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import javax.crypto.KeyGenerator
import javax.crypto.Mac
import javax.crypto.SecretKey

private const val channelName = "ai.popcorn/mobile"
private const val label = "popcorn/mobile/v1"
private var activeChannel: MethodChannel? = null

private fun hasStrongBox(context: Context): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
        context.packageManager.hasSystemFeature(PackageManager.FEATURE_STRONGBOX_KEYSTORE)

private fun generateHmacKey(alias: String, requireAuth: Boolean, strongBox: Boolean): SecretKey {
    val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN)
        .setUserAuthenticationRequired(requireAuth)
    if (strongBox && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        spec.setIsStrongBoxBacked(true)
    }
    if (requireAuth && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
    }
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, "AndroidKeyStore").run {
        init(spec.build())
        generateKey()
    }
}

private fun initMac(key: SecretKey): Mac =
    Mac.getInstance("HmacSHA256").apply { init(key) }

// Prefer StrongBox when available and working, falling back cleanly to the
// hardware-backed Android Keystore TEE if StrongBox is absent or rejects the
// key configuration (for example on OEM KeyMint implementations).
private fun createDelegationSecret(context: Context, store: KeyStore, alias: String): ByteArray {
    if (hasStrongBox(context)) {
        try {
            val key = generateHmacKey(alias, requireAuth = false, strongBox = true)
            return initMac(key).doFinal(label.toByteArray())
        } catch (_: StrongBoxUnavailableException) {
            runCatching { store.deleteEntry(alias) }
        } catch (_: ProviderException) {
            runCatching { store.deleteEntry(alias) }
        } catch (_: GeneralSecurityException) {
            runCatching { store.deleteEntry(alias) }
        }
    }
    val key = generateHmacKey(alias, requireAuth = false, strongBox = false)
    return initMac(key).doFinal(label.toByteArray())
}

private fun delegationSecret(context: Context): ByteArray {
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    val alias = "StrongBox/popcorn-v1"
    val existing = store.getKey(alias, null) as? SecretKey
    if (existing != null) {
        try {
            return initMac(existing).doFinal(label.toByteArray())
        } catch (e: Exception) {
            // Recover from a stale/unusable unpaired key (such as an earlier
            // v0.1.11 key created with setUnlockedDeviceRequired(true) after a
            // non-strong unlock). Never delete a key once a paired session exists.
            val hasSession = File(context.noBackupFilesDir, "session.cbor").exists()
            if (!hasSession) {
                runCatching { store.deleteEntry(alias) }
                return createDelegationSecret(context, store, alias)
            }
            throw e
        }
    }
    return createDelegationSecret(context, store, alias)
}

// Root access requires a fresh strong biometric authentication per operation.
private fun rootMac(context: Context): Mac {
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    val alias = "StrongBox/popcorn-root-v1"
    val existing = store.getKey(alias, null) as? SecretKey
    if (existing != null) {
        return initMac(existing)
    }
    if (hasStrongBox(context)) {
        try {
            val key = generateHmacKey(alias, requireAuth = true, strongBox = true)
            return initMac(key)
        } catch (_: StrongBoxUnavailableException) {
            runCatching { store.deleteEntry(alias) }
        } catch (_: ProviderException) {
            runCatching { store.deleteEntry(alias) }
        } catch (_: GeneralSecurityException) {
            runCatching { store.deleteEntry(alias) }
        }
    }
    val key = generateHmacKey(alias, requireAuth = true, strongBox = false)
    return initMac(key)
}

private fun describeKeystoreError(e: Exception): String {
    val parts = mutableListOf(e.javaClass.simpleName)
    e.message?.trim()?.takeIf { it.isNotEmpty() }?.let { parts.add(it) }
    e.cause?.let { cause ->
        val causeName = cause.javaClass.simpleName
        val causeMsg = cause.message?.trim()?.takeIf { it.isNotEmpty() }
        parts.add(if (causeMsg != null) "$causeName: $causeMsg" else causeName)
    }
    return parts.joinToString(": ").replace(Regex("\\s+"), " ").take(200)
}

class MainActivity : FlutterFragmentActivity() {
    private var networkCallbackRegistered = false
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
                    "delegation" -> result.success(delegationSecret(this))
                    "unlock" -> {
                        val crypto = BiometricPrompt.CryptoObject(rootMac(this))
                        val prompt = BiometricPrompt(this, object : BiometricPrompt.AuthenticationCallback() {
                            override fun onAuthenticationSucceeded(auth: BiometricPrompt.AuthenticationResult) {
                                try {
                                    val authenticatedMac = auth.cryptoObject?.mac
                                        ?: throw IllegalStateException("Missing authenticated MAC")
                                    result.success(authenticatedMac.doFinal(label.toByteArray()))
                                } catch (e: Exception) {
                                    result.error("BIOMETRIC", describeKeystoreError(e), null)
                                }
                            }
                            override fun onAuthenticationError(code: Int, message: CharSequence) {
                                result.error("BIOMETRIC", "Confirmation required ($code)", null)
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
            } catch (e: Exception) {
                result.error("KEYSTORE", describeKeystoreError(e), null)
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            networkCallbackRegistered = runCatching {
                getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
                true
            }.getOrDefault(false)
            runCatching {
                val task = JobInfo.Builder(42, ComponentName(this, RefreshJob::class.java))
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                    .setPeriodic(15 * 60 * 1000L).build()
                getSystemService(JobScheduler::class.java).schedule(task)
            }
        }
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        if (networkCallbackRegistered && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            runCatching {
                getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(callback)
            }
            networkCallbackRegistered = false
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
