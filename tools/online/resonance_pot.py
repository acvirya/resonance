# SPDX-License-Identifier: GPL-3.0-or-later
"""Bridge yt-dlp's per-request provider selection to the resolver process."""
import os
import sys
from pathlib import Path

from yt_dlp.extractor.youtube.pot.provider import register_preference
from yt_dlp_plugins.extractor.getpot_bgutil_script import BgUtilScriptNodePTP


def prefer(provider, name):
    @register_preference(provider)
    def preference(_, request):
        return 500 if os.getenv("RESONANCE_POT_PREFERRED") == name else 0

    request_token = provider._real_request_pot

    def report(self, request):
        result = request_token(self, request)
        if result.po_token:
            print(f"resonance-pot:{name}", file=sys.stderr)
        return result

    provider._real_request_pot = report


prefer(BgUtilScriptNodePTP, "bgutil")
if sys.platform == "win32":
    # PyInstaller does not add a plugin's vendored dependencies to sys.path.
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
    from getpot_wpc import WPCPTP
    prefer(WPCPTP, "wpc")
