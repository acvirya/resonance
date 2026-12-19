package com.virya.tauri_app.kotlin

import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.w3c.dom.Document
import org.w3c.dom.Element
import java.io.File
import java.util.zip.ZipFile
import javax.xml.XMLConstants
import javax.xml.parsers.DocumentBuilderFactory
import javax.xml.transform.TransformerFactory
import javax.xml.transform.dom.DOMSource
import javax.xml.transform.stream.StreamResult

@CacheableTask
abstract class GenerateNetworkSecurityConfig : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val verifierArchive: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val outputDirectory: DirectoryProperty

    @TaskAction
    fun generate() {
        val document = networkSecurityConfig(verifierArchive.singleFile)
        val output = outputDirectory.file("xml/resonance_network_security_config.xml").get().asFile
        output.parentFile.mkdirs()
        TransformerFactory.newInstance().newTransformer().transform(DOMSource(document), StreamResult(output))
    }
}

internal fun networkSecurityConfig(verifierArchive: File): Document {
    // The verifier's AAR ships the current allowlist for signed certificate revocation lists.
    // Android does not merge network security XML resources.
    val document = ZipFile(verifierArchive).use { archive ->
        val entry = requireNotNull(archive.getEntry("res/xml/network_security_config.xml")) {
            "The Android TLS verifier is missing its network security configuration"
        }
        archive.getInputStream(entry).use { source ->
            val factory = DocumentBuilderFactory.newDefaultInstance()
            factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
            factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_DTD, "")
            factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_SCHEMA, "")
            factory.newDocumentBuilder().parse(source)
        }
    }
    val root = document.documentElement
    val baseConfigs = root.getElementsByTagName("base-config")
    require(root.tagName == "network-security-config" && baseConfigs.length == 1 &&
        (baseConfigs.item(0) as Element).getAttribute("cleartextTrafficPermitted") == "false") {
        "The Android TLS verifier must disable cleartext traffic by default"
    }

    // The Android WebView plays through the app's IPv4 loopback proxy.
    val loopback = document.createElement("domain-config")
    loopback.setAttribute("cleartextTrafficPermitted", "true")
    val domain = document.createElement("domain")
    domain.setAttribute("includeSubdomains", "false")
    domain.textContent = "127.0.0.1"
    loopback.appendChild(domain)
    root.appendChild(loopback)
    return document
}
