//! Native clipboard bindings. Selection ownership, format negotiation and
//! bitmap decoding live in `stencil-clipboard`; only data conversion and
//! scheduling belong at the JavaScript boundary. On Android/Termux, text
//! operations shell out to the Termux:API CLI bridge.

use napi::{JsString, bindgen_prelude::*};
use napi_derive::napi;
#[cfg(not(target_os = "android"))]
use stencil_clipboard::PictureAs;

use crate::{js, task};

/// Encoded clipboard picture and the MIME type of its bytes.
#[napi(object)]
pub struct ClipboardImage {
	/// Encoded picture data.
	pub data:      Uint8Array,
	/// Image MIME type, PNG unless the caller requests the original encoding.
	pub mime_type: String,
}

/// Controls whether clipboard reads can return the copied encoding.
#[napi(object)]
pub struct ClipboardImageOptions {
	/// Keep a supported original image, including animations, instead of
	/// flattening to PNG.
	pub preserve_encoding: bool,
}

/// Copy plain text synchronously so writes stay in invocation order.
///
/// # Errors
/// Returns a native error when the clipboard is unavailable or rejects the
/// write.
#[napi]
pub fn copy_to_clipboard(text: JsString) -> Result<()> {
	let text = js::utf8(text)?;
	#[cfg(target_os = "android")]
	{
		use std::io::Write;
		use std::process::{Command, Stdio};

		let mut child = Command::new("termux-clipboard-set")
			.stdin(Stdio::piped())
			.stdout(Stdio::null())
			.stderr(Stdio::piped())
			.spawn()
			.map_err(|err| {
				Error::from_reason(format!(
					"Failed to start termux-clipboard-set: {err}. Install Termux:API."
				))
			})?;
		child
			.stdin
			.take()
			.ok_or_else(|| Error::from_reason("Failed to open Termux clipboard stdin"))?
			.write_all(text.as_bytes())
			.map_err(|err| Error::from_reason(format!("Failed to write clipboard text: {err}")))?;
		let output = child
			.wait_with_output()
			.map_err(|err| Error::from_reason(format!("Failed to wait for Termux clipboard: {err}")))?;
		if !output.status.success() {
			return Err(Error::from_reason(format!(
				"termux-clipboard-set failed: {}",
				String::from_utf8_lossy(&output.stderr).trim()
			)));
		}
		Ok(())
	}
	#[cfg(not(target_os = "android"))]
	{
		stencil_clipboard::set_text(&text)
			.map_err(|error| Error::from_reason(format!("Failed to write clipboard text: {error}")))
	}
}

/// Read plain text off the JS thread. No text is distinct from a failed read.
#[napi]
pub fn read_text_from_clipboard() -> task::Promise<Option<String>> {
	task::blocking("clipboard.read_text", (), move |_| {
		#[cfg(target_os = "android")]
		{
			let output = std::process::Command::new("termux-clipboard-get")
				.output()
				.map_err(|err| {
					Error::from_reason(format!(
						"Failed to start termux-clipboard-get: {err}. Install Termux:API."
					))
				})?;
			if !output.status.success() {
				return Err(Error::from_reason(format!(
					"termux-clipboard-get failed: {}",
					String::from_utf8_lossy(&output.stderr).trim()
				)));
			}
			let text = String::from_utf8_lossy(&output.stdout).into_owned();
			Ok((!text.is_empty()).then_some(text))
		}
		#[cfg(not(target_os = "android"))]
		{
			stencil_clipboard::text()
				.map_err(|error| Error::from_reason(format!("Failed to read clipboard text: {error}")))
		}
	})
}

/// Read POSIX paths from macOS file-URL pasteboard items, in selection order.
/// Other systems have no Finder selection.
#[napi]
pub fn read_mac_file_urls_from_clipboard() -> task::Promise<Vec<String>> {
	task::blocking("clipboard.read_files", (), move |_| {
		#[cfg(target_os = "macos")]
		let files = stencil_clipboard::mac::files();
		#[cfg(not(target_os = "macos"))]
		let files = Vec::new();
		Ok(files)
	})
}

/// Read a clipboard picture as PNG by default. A missing picture resolves
/// empty; a failed transfer or undecodable bitmap rejects the promise.
#[napi]
pub fn read_image_from_clipboard(
	options: Option<ClipboardImageOptions>,
) -> task::Promise<Option<ClipboardImage>> {
	#[cfg(target_os = "android")]
	{
		let _ = options;
		task::blocking("clipboard.read_image", (), move |_| Ok(None))
	}
	#[cfg(not(target_os = "android"))]
	{
		let representation = if options.is_some_and(|options| options.preserve_encoding) {
			PictureAs::Copied
		} else {
			PictureAs::Png
		};
		task::blocking("clipboard.read_image", (), move |_| {
			let image = stencil_clipboard::image(representation).map_err(|error| {
				Error::from_reason(format!("Failed to read clipboard image: {error}"))
			})?;
			Ok(image.map(|(kind, bytes)| ClipboardImage {
				data:      Uint8Array::from(bytes),
				mime_type: kind.mime().to_owned(),
			}))
		})
	}
}
