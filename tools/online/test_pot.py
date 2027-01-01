# SPDX-License-Identifier: GPL-3.0-or-later
"""Offline integration test with the pinned yt-dlp Python release.

Run after tools:prepare with yt-dlp installed in the test interpreter.
"""
import contextlib
import io
import os
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

from yt_dlp import YoutubeDL
from yt_dlp.extractor.youtube import YoutubeIE
from yt_dlp.extractor.youtube.pot._director import initialize_pot_director
from yt_dlp.extractor.youtube.pot.provider import (
    PoTokenContext, PoTokenProviderError, PoTokenRequest, PoTokenResponse,
)

bundle = Path(__file__).resolve().parents[2] / "src-tauri/resources/online/pot-plugins/pot"
sys.path.insert(0, str(bundle))
from yt_dlp_plugins.extractor.getpot_bgutil_script import BgUtilScriptNodePTP
from getpot_wpc import WPCPTP


class ProviderTest(unittest.TestCase):
    def test_provider_fallback(self):
        attempts = []
        failing = set()

        def fake(name):
            def request(_, __):
                attempts.append(name)
                if name in failing:
                    raise PoTokenProviderError("simulated failure")
                return PoTokenResponse(po_token="cHJpdmF0ZQ==")
            return request

        with (patch.object(BgUtilScriptNodePTP, "_real_request_pot", fake("bgutil")),
              patch.object(WPCPTP, "_real_request_pot", fake("wpc")),
              patch.object(BgUtilScriptNodePTP, "is_available", return_value=True),
              patch.object(WPCPTP, "is_available", return_value=True)):
            from yt_dlp_plugins.extractor import resonance_pot
            self.assertIsNotNone(resonance_pot)
            request = PoTokenRequest(
                context=PoTokenContext.GVS, innertube_context={"client": {"clientName": "WEB"}},
                video_id="aaaaaaaaaaa", bypass_cache=True,
            )
            for first, failures, order in [
                ("bgutil", {"bgutil"}, ["bgutil", "wpc"]),
                ("wpc", set(), ["wpc"]),
                ("wpc", {"wpc"}, ["wpc", "bgutil"]),
                ("bgutil", {"bgutil", "wpc"}, ["bgutil", "wpc"]),
            ]:
                attempts.clear()
                failing = failures
                log = io.StringIO()
                with (patch.dict(os.environ, RESONANCE_POT_PREFERRED=first),
                      contextlib.redirect_stderr(log), YoutubeDL({"quiet": True}) as ydl):
                    director = initialize_pot_director(YoutubeIE(ydl))
                    result = director.get_po_token(request)
                self.assertEqual(attempts, order)
                if len(failures) == 2:
                    self.assertIsNone(result)
                    self.assertNotIn("resonance-pot:", log.getvalue())
                else:
                    self.assertIsNotNone(result)
                    self.assertIn(f"resonance-pot:{order[-1]}", log.getvalue())
                self.assertNotIn("cHJpdmF0ZQ", log.getvalue())


if __name__ == "__main__":
    unittest.main()
