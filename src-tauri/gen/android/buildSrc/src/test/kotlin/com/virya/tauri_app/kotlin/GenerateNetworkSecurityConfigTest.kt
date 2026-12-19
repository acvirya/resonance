package com.virya.tauri_app.kotlin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.w3c.dom.Element
import org.xml.sax.SAXParseException
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class GenerateNetworkSecurityConfigTest {
    @get:Rule
    val temp = TemporaryFolder()

    @Test
    fun `keeps upstream trust anchors and revocation domains and adds only the local proxy`() {
        val config = networkSecurityConfig(archive("""
            <network-security-config>
              <base-config cleartextTrafficPermitted="false">
                <trust-anchors><certificates src="system" /></trust-anchors>
              </base-config>
              <domain-config cleartextTrafficPermitted="true">
                <domain includeSubdomains="true">crl.example.test</domain>
              </domain-config>
            </network-security-config>
        """.trimIndent()))

        val base = config.getElementsByTagName("base-config").item(0) as Element
        assertEquals("false", base.getAttribute("cleartextTrafficPermitted"))
        assertEquals("system", (base.getElementsByTagName("certificates").item(0) as Element).getAttribute("src"))
        val domains = config.getElementsByTagName("domain")
        assertEquals(2, domains.length)
        val revocation = domains.item(0) as Element
        assertEquals("crl.example.test", revocation.textContent)
        assertEquals("true", revocation.getAttribute("includeSubdomains"))
        val proxy = domains.item(1) as Element
        assertEquals("127.0.0.1", proxy.textContent)
        assertEquals("false", proxy.getAttribute("includeSubdomains"))
        assertEquals("true", (proxy.parentNode as Element).getAttribute("cleartextTrafficPermitted"))
    }

    @Test
    fun `rejects a missing or permissive verifier policy`() {
        assertThrows(IllegalArgumentException::class.java) { networkSecurityConfig(archive(null)) }
        assertThrows(IllegalArgumentException::class.java) {
            networkSecurityConfig(archive("""
                <network-security-config><base-config cleartextTrafficPermitted="true" /></network-security-config>
            """.trimIndent()))
        }
    }

    @Test
    fun `rejects declarations that could make the XML parser load external resources`() {
        assertThrows(SAXParseException::class.java) {
            networkSecurityConfig(archive("""
                <!DOCTYPE network-security-config SYSTEM "https://example.test/policy.dtd">
                <network-security-config><base-config cleartextTrafficPermitted="false" /></network-security-config>
            """.trimIndent()))
        }
    }

    private fun archive(policy: String?): File = temp.newFile().also { file ->
        ZipOutputStream(file.outputStream()).use { zip ->
            if (policy != null) {
                zip.putNextEntry(ZipEntry("res/xml/network_security_config.xml"))
                zip.write(policy.toByteArray())
                zip.closeEntry()
            }
        }
    }
}
