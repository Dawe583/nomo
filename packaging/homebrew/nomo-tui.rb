# Draft Homebrew formula for the NOMO Rust terminal client.
# Fill in a release with:
#   node packaging/homebrew/update-formula.mjs <version> <path/to/SHA256SUMS>
# Copy the filled formula to Formula/nomo-tui.rb in Dawe583/homebrew-nomo
# only after the release is published and David approves publishing the formula.
# Linux uses GNU builds. The tap repository has not been created yet.
class NomoTui < Formula
  desc "Terminal client for the NOMO AI agent workbench"
  homepage "https://github.com/Dawe583/nomo"
  version "VERSION"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/Dawe583/nomo/releases/download/vVERSION/nomo-VERSION-aarch64-apple-darwin.tar.gz"
      sha256 "SHA256_AARCH64_APPLE_DARWIN"
    end
    on_intel do
      url "https://github.com/Dawe583/nomo/releases/download/vVERSION/nomo-VERSION-x86_64-apple-darwin.tar.gz"
      sha256 "SHA256_X86_64_APPLE_DARWIN"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/Dawe583/nomo/releases/download/vVERSION/nomo-VERSION-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "SHA256_AARCH64_UNKNOWN_LINUX_GNU"
    end
    on_intel do
      url "https://github.com/Dawe583/nomo/releases/download/vVERSION/nomo-VERSION-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "SHA256_X86_64_UNKNOWN_LINUX_GNU"
    end
  end

  def install
    if File.file?("nomo-tui")
      bin.install "nomo-tui"
      prefix.install "LICENSE" if File.file?("LICENSE")
    else
      archive = File.basename(stable.url, ".tar.gz")
      bin.install File.join(archive, "nomo-tui")
      license_path = File.join(archive, "LICENSE")
      prefix.install license_path if File.file?(license_path)
    end
  end

  def caveats
    <<~EOS
      nomo-tui is the terminal frontend for the NOMO Node.js CLI.
      Set NOMO_TUI_RS_BIN=#{opt_bin}/nomo-tui and run: nomo tui
    EOS
  end

  test do
    assert_predicate bin/"nomo-tui", :executable?
  end
end
