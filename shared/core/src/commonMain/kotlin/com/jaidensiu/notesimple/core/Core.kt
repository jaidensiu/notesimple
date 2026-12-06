package com.jaidensiu.notesimple.core

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.serializer

/** A failure reported by the Rust core, with its stable error code (io, no_space, password, duplicate, ...). */
class CoreException(val code: String, message: String, method: String) : Exception("$method failed [$code]: $message")

val CoreJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    encodeDefaults = true
}

/**
 * Typed, suspending access to the core's JSON API. All calls run on [io]; the core itself is thread-safe.
 * Errors are never swallowed: they surface as [CoreException] carrying the core's error code.
 */
class Core(private val io: CoroutineDispatcher) {
    suspend fun raw(method: String, args: JsonObject = JsonObject(emptyMap())): JsonElement =
        withContext(io) { callBlocking(method, args) }

    suspend inline fun <reified T> call(
        method: String,
        noinline args: JsonObjectBuilder.() -> Unit = {
        },
    ): T = decode(serializer<T>(), raw(method, buildJsonObject(args)))

    fun <T> decode(d: DeserializationStrategy<T>, e: JsonElement): T = CoreJson.decodeFromJsonElement(d, e)

    fun callBlocking(method: String, args: JsonObject): JsonElement {
        val out = CoreJson.parseToJsonElement(NativeCore.call(method, args.toString())).jsonObject
        out["ok"]?.let { return it }
        val err = out["err"]?.jsonObject
        val code = err?.get("code")?.jsonPrimitive?.contentOrNull ?: "unknown"
        val msg = err?.get("message")?.jsonPrimitive?.contentOrNull ?: "no message"
        throw CoreException(code, msg, method)
    }
}
