package com.virya.tauri_app

import android.app.Activity
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.annotation.Keep
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.AuthorizationResult
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope

@Keep
@InvokeArg
class CatalogueAuthorizationArgs {
    var interactive: Boolean = false
}

@Keep
@TauriPlugin
class CatalogueSyncPlugin(private val activity: Activity) : Plugin(activity) {
    private val authorization by lazy { Identity.getAuthorizationClient(activity) }
    private val scope = Scope("https://www.googleapis.com/auth/drive.appdata")

    @Command
    fun authorize(invoke: Invoke) {
        val interactive = invoke.parseArgs(CatalogueAuthorizationArgs::class.java).interactive
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) {
                respond(invoke, "cancelled")
                return@runOnUiThread
            }
            val task = try {
                val request = AuthorizationRequest.builder().setRequestedScopes(listOf(scope)).build()
                authorization.authorize(request)
            } catch (error: RuntimeException) {
                handleError(invoke, error)
                return@runOnUiThread
            }
            task.addOnSuccessListener { result -> handleResult(invoke, result, interactive) }
                .addOnFailureListener { error -> handleError(invoke, error) }
                .addOnCanceledListener { respond(invoke, "cancelled") }
        }
    }

    private fun handleResult(invoke: Invoke, result: AuthorizationResult, interactive: Boolean) {
        val pending = result.pendingIntent
        if (result.hasResolution() && pending != null) {
            if (!interactive) {
                respond(invoke, "consent")
                return
            }
            try {
                startIntentSenderForResult(invoke, IntentSenderRequest.Builder(pending).build(), "consentResult")
            } catch (_: RuntimeException) {
                respond(invoke, "unavailable")
            }
            return
        }
        val token = result.accessToken
        if (token.isNullOrBlank()) respond(invoke, "consent")
        else invoke.resolve(JSObject().apply { put("token", token) })
    }

    @Keep
    @ActivityCallback
    fun consentResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK || result.data == null) {
            respond(invoke, "cancelled")
            return
        }
        try {
            handleResult(invoke, authorization.getAuthorizationResultFromIntent(result.data), false)
        } catch (error: ApiException) {
            handleError(invoke, error)
        }
    }

    private fun handleError(invoke: Invoke, error: Exception) {
        val status = when ((error as? ApiException)?.statusCode) {
            CommonStatusCodes.NETWORK_ERROR, CommonStatusCodes.TIMEOUT -> "network"
            CommonStatusCodes.SIGN_IN_REQUIRED, CommonStatusCodes.RESOLUTION_REQUIRED -> "consent"
            CommonStatusCodes.CANCELED -> "cancelled"
            else -> "unavailable"
        }
        respond(invoke, status)
    }

    private fun respond(invoke: Invoke, status: String) {
        invoke.resolve(JSObject().apply { put("status", status) })
    }
}
