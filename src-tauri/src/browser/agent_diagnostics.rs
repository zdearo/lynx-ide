//! Diagnostics tools: JavaScript evaluation (only with explicit opt-in), DOM and computed style
//! inspection, request details, real performance metrics, per-tab viewport and element captures.
//!
//! Everything here uses the page's own engine through Lynx's controlled DevTools channel. The
//! agent never gets a DevTools port or an arbitrary protocol method: each tool validates its
//! arguments, bounds time and output, and leaves credentials, tokens and bodies out of what it
//! returns.

use lynx_browser_protocol::frame_buffer::{MAX_HEIGHT, MAX_WIDTH};

use super::*;

/// Longest JavaScript expression `browser_evaluate` accepts.
const MAX_EVALUATE_EXPRESSION: usize = 4_000;
/// Longest value `browser_evaluate` returns to the agent.
const MAX_EVALUATE_RESULT: usize = 16_000;
/// Longest error text reported from an evaluation.
const MAX_EVALUATE_ERROR: usize = 2_000;
/// DevTools terminates an awaited evaluation after this many milliseconds.
const EVALUATE_CDP_TIMEOUT_MS: u64 = 3_000;
/// Lynx gives up waiting for the engine shortly after the DevTools timeout.
const EVALUATE_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_INSPECT_ATTRIBUTES: usize = 24;
const MAX_INSPECT_ATTRIBUTE_CHARS: usize = 300;
const MAX_INSPECT_STYLE_CHARS: usize = 180;
const MAX_INSPECT_TEXT_CHARS: usize = 400;
const MAX_PERFORMANCE_TEXT: usize = 16_000;
const MIN_VIEWPORT_WIDTH: u32 = 100;
const MIN_VIEWPORT_HEIGHT: u32 = 100;
const MAX_VIEWPORT_WIDTH: u32 = 4_096;
const MAX_VIEWPORT_HEIGHT: u32 = 4_096;
const MIN_DEVICE_SCALE: f64 = 1.0;
const MAX_DEVICE_SCALE: f64 = 4.0;

impl PageCall {
    /// Runs one of the diagnostics tools. The router only sends it the six it owns.
    pub(super) fn run_diagnostic(
        &self,
        tool: Tool,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        match tool {
            Tool::Evaluate => self.diag_evaluate(arguments),
            Tool::Inspect => self.diag_inspect(arguments),
            Tool::NetworkDetails => self.diag_network_details(arguments),
            Tool::Performance => self.diag_performance(),
            Tool::Viewport => self.diag_viewport(arguments),
            Tool::ScreenshotElement => self.diag_screenshot_element(arguments),
            other => Err(ToolFailure::UnknownTool(other.name().to_owned())),
        }
    }

    /// Refuses reading or changing a page the person typed in, the same as the other read tools.
    fn diag_require_readable_page(&self) -> Result<(), ToolFailure> {
        self.require_allowed_page()?;
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        Ok(())
    }

    fn diag_require_evaluate_allowed(&self) -> Result<(), ToolFailure> {
        if !self.policy.evaluate_allowed() {
            return Err(Refusal::EvaluateNotAllowed.into());
        }
        if self.policy.access() != AgentBrowserAccess::Full {
            return Err(Refusal::ReadOnly.into());
        }
        Ok(())
    }

    /// Evaluates one JavaScript expression in the page under an explicit opt-in, with a strict
    /// expression size, timeout and result limit. No protocol method or native binding is exposed.
    fn diag_evaluate(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.diag_require_evaluate_allowed()?;
        self.diag_require_readable_page()?;
        let expression = text_argument(arguments, "expression")?;
        if expression.trim().is_empty() {
            return Err(ToolFailure::BadArguments(
                "expression is required and must not be empty".to_owned(),
            ));
        }
        let length = expression.chars().count();
        if length > MAX_EVALUATE_EXPRESSION {
            return Err(ToolFailure::BadArguments(format!(
                "expression is {length} characters long; the limit is {MAX_EVALUATE_EXPRESSION}"
            )));
        }
        let answer = self.service.cdp(
            self.page,
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
                "userGesture": false,
                "silent": true,
                "timeout": EVALUATE_CDP_TIMEOUT_MS,
            }),
            EVALUATE_TIMEOUT,
        )?;
        // While the expression waited, the person may have taken the tab, typed in it, or the
        // expression may have navigated to a site the agent may not use. Never return its answer.
        if self.service.holder_of(self.page) == Holder::Person {
            return Err(Refusal::PersonInControl.into());
        }
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        self.leave_forbidden_site()?;
        if let Some(details) = answer.get("exceptionDetails") {
            let message = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("the expression raised an error");
            return Err(ToolFailure::Failed(format!(
                "the expression failed: {}",
                diag_clip(&diag_clean(message), MAX_EVALUATE_ERROR)
            )));
        }
        let result = &answer["result"];
        let rendered = if let Some(value) = result.get("value") {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        } else if let Some(value) = result["unserializableValue"].as_str() {
            value.to_owned()
        } else if let Some(description) = result["description"].as_str() {
            description.to_owned()
        } else {
            result["type"].as_str().unwrap_or("undefined").to_owned()
        };
        let clipped = diag_clip(&rendered, MAX_EVALUATE_RESULT);
        Ok(ToolOutput::text(format!("Evaluation result:\n{clipped}")))
    }

    /// Shows an element's DOM attributes, box, state, text excerpt and computed styles.
    fn diag_inspect(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.diag_require_readable_page()?;
        let reference = text_argument(arguments, "ref")?;
        let node = self.node_of(&reference)?;
        let info = self.call_on_node(node, INSPECT_ELEMENT, &[])?;
        if info.is_null() || info["tag"].as_str().is_none() {
            return Err(ToolFailure::ElementGone);
        }
        let tag = info["tag"].as_str().unwrap_or("element");
        let mut text = format!("Element {reference}: <{tag}>");
        if let Some(name) = self.refs().name_of(&reference) {
            text.push_str(&format!(" \"{}\"", diag_scrub_urls(name)));
        }
        text.push('\n');
        let rect = &info["rect"];
        let width = rect["width"].as_f64().unwrap_or(0.0);
        let height = rect["height"].as_f64().unwrap_or(0.0);
        let x = rect["x"].as_f64().unwrap_or(0.0);
        let y = rect["y"].as_f64().unwrap_or(0.0);
        text.push_str(&format!(
            "Box: {:.1}×{:.1} at ({:.1}, {:.1}) in the viewport{}\n",
            width,
            height,
            x,
            y,
            if info["visible"].as_bool() == Some(true) {
                ""
            } else {
                " (not visible)"
            }
        ));
        if let Some(children) = info["children"].as_u64() {
            text.push_str(&format!("Children: {children}\n"));
        }
        if let Some(state) = info["state"].as_object()
            && !state.is_empty()
        {
            let pairs: Vec<String> = state
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            text.push_str(&format!("State: {}\n", pairs.join(", ")));
        }
        if let Some(attributes) = info["attributes"].as_array() {
            let mut shown = 0usize;
            let mut lines = Vec::new();
            for attribute in attributes {
                let Some(name) = attribute["name"].as_str() else {
                    continue;
                };
                if diag_sensitive_attribute(name) {
                    continue;
                }
                if shown >= MAX_INSPECT_ATTRIBUTES {
                    break;
                }
                let raw = attribute["value"].as_str().unwrap_or("");
                let value = diag_safe_attribute(name, raw);
                lines.push(format!("  {}: {value}", diag_clip(name, 80)));
                shown += 1;
            }
            if !lines.is_empty() {
                text.push_str("Attributes:\n");
                text.push_str(&lines.join("\n"));
                text.push('\n');
            }
        }
        if let Some(computed) = info["computed"].as_object()
            && !computed.is_empty()
        {
            text.push_str("Computed styles:\n");
            for (name, value) in computed {
                let value = value.as_str().unwrap_or("");
                if value.is_empty() {
                    continue;
                }
                text.push_str(&format!(
                    "  {name}: {}\n",
                    diag_clip(
                        &diag_scrub_urls(&diag_clean(value)),
                        MAX_INSPECT_STYLE_CHARS
                    )
                ));
            }
        }
        if let Some(excerpt) = info["text"].as_str()
            && !excerpt.trim().is_empty()
        {
            text.push_str(&format!(
                "Text: {}\n",
                diag_clip(
                    &diag_scrub_urls(&diag_clean(excerpt.trim())),
                    MAX_INSPECT_TEXT_CHARS
                )
            ));
        }
        Ok(ToolOutput::text(diag_clip(&text, MAX_PERFORMANCE_TEXT)))
    }

    /// Details for one request from the page's network log: status, headers without credentials
    /// or tokens, timing and size. Bodies are never stored or returned.
    fn diag_network_details(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.diag_require_readable_page()?;
        let request_id = text_argument(arguments, "requestId")?;
        let request_id = request_id.trim();
        if request_id.is_empty() || request_id.chars().count() > 120 {
            return Err(ToolFailure::BadArguments(
                "requestId is required and must be a short request id".to_owned(),
            ));
        }
        match self.service.log_of(self.page).network_details(request_id) {
            Some(details) => Ok(ToolOutput::text(details)),
            None => Err(ToolFailure::BadArguments(format!(
                "no request has the id {request_id} since the page loaded; use browser_network to see requests and their ids"
            ))),
        }
    }

    /// Real metrics from the page: CDP performance counters, layout viewport/content size, DOM
    /// counters and the current media viewport.
    fn diag_performance(&self) -> Result<ToolOutput, ToolFailure> {
        self.diag_require_readable_page()?;
        let _ = self.cdp("Performance.enable", json!({}));
        let metrics = self
            .cdp("Performance.getMetrics", json!({}))
            .map_err(|failure| {
                ToolFailure::Failed(format!("performance metrics unavailable: {failure}"))
            })?;
        let layout = self.cdp("Page.getLayoutMetrics", json!({})).ok();
        let counters = self.cdp("Memory.getDOMCounters", json!({})).ok();
        let viewport = self.diag_viewport_report().ok();

        let mut text = String::from("Performance metrics for this page:\n");
        if let Some(report) = &viewport {
            text.push_str(&format!(
                "Viewport: {}×{} CSS pixels at device scale factor {:.2}\n",
                report.width, report.height, report.dpr
            ));
        }
        if let Some(layout) = &layout {
            text.push_str("Layout (CSS pixels):\n");
            for name in ["layoutViewport", "visualViewport", "contentSize"] {
                let block = &layout[name];
                if block.is_null() {
                    continue;
                }
                text.push_str(&format!(
                    "  {name}: width={} height={} pageX={} pageY={} scale={}\n",
                    block["clientWidth"],
                    block["clientHeight"],
                    block["pageX"],
                    block["pageY"],
                    block["scale"]
                ));
            }
        }
        if let Some(counters) = &counters {
            text.push_str(&format!(
                "DOM counters: documents={} nodes={} listeners={}\n",
                counters["documents"], counters["nodes"], counters["jsEventListeners"]
            ));
        }
        if let Some(list) = metrics["metrics"].as_array() {
            if list.is_empty() {
                text.push_str("Performance metrics: none reported yet.\n");
            } else {
                text.push_str("Metrics (durations in seconds):\n");
                for metric in list {
                    let Some(name) = metric["name"].as_str() else {
                        continue;
                    };
                    let Some(value) = metric["value"].as_f64() else {
                        continue;
                    };
                    text.push_str(&format!("  {name}: {}\n", diag_number(value)));
                }
            }
        } else {
            text.push_str("Performance metrics: none reported yet.\n");
        }
        Ok(ToolOutput::text(diag_clip(&text, MAX_PERFORMANCE_TEXT)))
    }

    /// Sets this tab's own viewport and device scale factor. The override stays with the page
    /// when the window or the canvas surface is resized.
    fn diag_viewport(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        if self.policy.access() == AgentBrowserAccess::ReadOnly {
            return Err(Refusal::ReadOnly.into());
        }
        self.diag_require_readable_page()?;
        let width = diag_u32_argument(arguments, "width", MIN_VIEWPORT_WIDTH, MAX_VIEWPORT_WIDTH)?;
        let height = diag_u32_argument(
            arguments,
            "height",
            MIN_VIEWPORT_HEIGHT,
            MAX_VIEWPORT_HEIGHT,
        )?;
        let scale = match arguments.get("deviceScaleFactor") {
            None | Some(Value::Null) => 1.0,
            Some(value) => value
                .as_f64()
                .filter(|scale| {
                    scale.is_finite()
                        && (MIN_DEVICE_SCALE..=MAX_DEVICE_SCALE).contains(scale)
                })
                .ok_or_else(|| {
                    ToolFailure::BadArguments(format!(
                        "deviceScaleFactor must be a number between {MIN_DEVICE_SCALE:.1} and {MAX_DEVICE_SCALE:.1}"
                    ))
                })?,
        };
        #[allow(clippy::cast_possible_truncation)]
        let device_scale = scale as f32;
        let physical_width = (f64::from(width) * f64::from(device_scale)).ceil();
        let physical_height = (f64::from(height) * f64::from(device_scale)).ceil();
        if physical_width > f64::from(MAX_WIDTH) || physical_height > f64::from(MAX_HEIGHT) {
            return Err(ToolFailure::BadArguments(format!(
                "viewport {width}×{height} at device scale factor {scale:.2} needs {physical_width:.0}×{physical_height:.0} physical pixels, above the frame limit {MAX_WIDTH}×{MAX_HEIGHT}"
            )));
        }
        self.service
            .set_page_viewport(self.page, width, height, device_scale)?;
        let mut last_report = None;
        let mut verified = false;
        for attempt in 0..20 {
            if let Ok(report) = self.diag_viewport_report() {
                if (report.width - f64::from(width)).abs() < 0.5
                    && (report.height - f64::from(height)).abs() < 0.5
                    && (report.dpr - scale).abs() < 0.01
                {
                    last_report = Some(report);
                    verified = true;
                    break;
                }
                last_report = Some(report);
            }
            if attempt < 19 {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        if !verified {
            return Err(match last_report {
                Some(report) => ToolFailure::Failed(format!(
                    "the page reports {}×{} CSS pixels at device scale factor {:.2}, not the requested {width}×{height} at {scale:.2}",
                    report.width, report.height, report.dpr
                )),
                None => ToolFailure::Failed(
                    "the page did not report its viewport after resizing".to_owned(),
                ),
            });
        }
        let reported = match last_report {
            Some(report) => format!(
                "The page reports {}×{} CSS pixels at device scale factor {:.2}.",
                report.width, report.height, report.dpr
            ),
            None => format!(
                "The page was resized to {width}×{height} CSS pixels at device scale factor {scale:.2}."
            ),
        };
        Ok(ToolOutput::text(format!(
            "Viewport set to {width}×{height} at device scale factor {scale:.2}. {reported} It stays with this tab across canvas or window resizes."
        )))
    }

    /// Takes a cropped PNG of one element, scrolling it into view first.
    fn diag_screenshot_element(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.diag_require_readable_page()?;
        let reference = text_argument(arguments, "ref")?;
        let node = self.node_of(&reference)?;
        self.cdp(
            "DOM.scrollIntoViewIfNeeded",
            json!({ "backendNodeId": node }),
        )
        .map_err(|_| ToolFailure::ElementGone)?;
        std::thread::sleep(Duration::from_millis(60));
        let rect = self.call_on_node(node, ELEMENT_CAPTURE_RECT, &[])?;
        if rect.is_null() || rect["tag"].as_str().is_none() {
            return Err(ToolFailure::ElementGone);
        }
        let tag = rect["tag"].as_str().unwrap_or("element");
        let width = rect["width"].as_f64().unwrap_or(0.0);
        let height = rect["height"].as_f64().unwrap_or(0.0);
        let x = rect["x"].as_f64().unwrap_or(0.0);
        let y = rect["y"].as_f64().unwrap_or(0.0);
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(ToolFailure::Failed(
                "the element has no visible size to capture".to_owned(),
            ));
        }
        let clip_width = width.ceil();
        let clip_height = height.ceil();
        let scale_factor = self
            .service
            .page_viewport(self.page)
            .map_or(1.0, |viewport| {
                let dpr = f64::from(viewport.device_scale_factor);
                if dpr.is_finite() && dpr > 0.0 {
                    dpr
                } else {
                    1.0
                }
            });
        let physical_width = (clip_width * scale_factor).ceil();
        let physical_height = (clip_height * scale_factor).ceil();
        if physical_width > f64::from(MAX_WIDTH) || physical_height > f64::from(MAX_HEIGHT) {
            return Err(ToolFailure::Failed(format!(
                "the element is too large to capture ({clip_width:.0}×{clip_height:.0} CSS pixels, {physical_width:.0}×{physical_height:.0} at device scale factor {scale_factor:.2}); the limit is {MAX_WIDTH}×{MAX_HEIGHT} physical pixels"
            )));
        }
        let clip_x = if x.is_finite() {
            x.floor().max(0.0)
        } else {
            0.0
        };
        let clip_y = if y.is_finite() {
            y.floor().max(0.0)
        } else {
            0.0
        };
        let clip = json!({
            "x": clip_x,
            "y": clip_y,
            "width": clip_width,
            "height": clip_height,
            "scale": 1,
        });
        let params = json!({
            "format": "png",
            "clip": clip.clone(),
            "captureBeyondViewport": true,
        });
        let (shot, fallback) = match self.cdp("Page.captureScreenshot", params) {
            Ok(shot) => (shot, false),
            Err(_) => {
                let shot = self
                    .cdp(
                        "Page.captureScreenshot",
                        json!({ "format": "png", "clip": clip }),
                    )
                    .map_err(|failure| {
                        ToolFailure::Failed(format!("element capture failed: {failure}"))
                    })?;
                (shot, true)
            }
        };
        let base64 = shot["data"]
            .as_str()
            .ok_or_else(|| ToolFailure::Failed("the page returned no picture".to_owned()))?
            .to_owned();
        if fallback
            && !diag_captured_crop_matches(
                &base64,
                clip_width,
                clip_height,
                physical_width,
                physical_height,
            )
        {
            return Err(ToolFailure::Failed(
                "the fallback capture did not return the cropped element image".to_owned(),
            ));
        }
        Ok(ToolOutput {
            content: vec![
                Content::Text(format!(
                    "Screenshot of {reference} ({tag}) at {clip_width:.0}×{clip_height:.0} CSS pixels."
                )),
                Content::Image {
                    base64,
                    mime: "image/png",
                },
            ],
        })
    }

    /// The real media viewport the page currently sees, or an error when the page cannot answer.
    fn diag_viewport_report(&self) -> Result<ViewportReport, ToolFailure> {
        let answer = self.service.cdp(
            self.page,
            "Runtime.evaluate",
            json!({
                "expression": "JSON.stringify({ width: innerWidth, height: innerHeight, dpr: devicePixelRatio })",
                "returnByValue": true,
                "silent": true,
            }),
            Duration::from_secs(2),
        )?;
        let value = answer["result"]["value"]
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or(Value::Null);
        let width = value["width"].as_f64().filter(|value| value.is_finite());
        let height = value["height"].as_f64().filter(|value| value.is_finite());
        let dpr = value["dpr"].as_f64().filter(|value| value.is_finite());
        match (width, height, dpr) {
            (Some(width), Some(height), Some(dpr)) => Ok(ViewportReport { width, height, dpr }),
            _ => Err(ToolFailure::Failed(
                "the page did not report its viewport".to_owned(),
            )),
        }
    }
}

struct ViewportReport {
    width: f64,
    height: f64,
    dpr: f64,
}

fn diag_u32_argument(
    arguments: &Value,
    name: &str,
    minimum: u32,
    maximum: u32,
) -> Result<u32, ToolFailure> {
    let Some(value) = arguments.get(name) else {
        return Err(ToolFailure::BadArguments(format!(
            "{name} is required and must be an integer between {minimum} and {maximum}"
        )));
    };
    let number = value
        .as_f64()
        .filter(|number| number.is_finite() && number.fract() == 0.0)
        .ok_or_else(|| {
            ToolFailure::BadArguments(format!(
                "{name} must be an integer between {minimum} and {maximum}"
            ))
        })?;
    if !(f64::from(minimum)..=f64::from(maximum)).contains(&number) {
        return Err(ToolFailure::BadArguments(format!(
            "{name} must be between {minimum} and {maximum}"
        )));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(number as u32)
}

fn diag_sensitive_attribute(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(), "value" | "nonce" | "integrity") {
        return true;
    }
    [
        "token",
        "secret",
        "passw",
        "auth",
        "session",
        "cookie",
        "csrf",
        "xsrf",
        "credential",
        "bearer",
        "private",
        "apikey",
        "api-key",
    ]
    .iter()
    .any(|pattern| lower.contains(*pattern))
        || lower == "key"
        || lower.ends_with("_key")
        || lower.ends_with("-key")
}

fn diag_safe_attribute(name: &str, value: &str) -> String {
    let lower_name = name.to_ascii_lowercase();
    let lower = value.to_ascii_lowercase();
    let clean = diag_clean(value);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if lower.contains("bearer ")
        || lower.contains("basic ")
        || lower.contains("token=")
        || lower.contains("password=")
        || lower.contains("secret=")
    {
        return "<redacted>".to_owned();
    }
    if lower_name.starts_with("on") && lower_name.len() > 2 {
        return "<event handler omitted>".to_owned();
    }
    if lower_name == "srcdoc" {
        return "<embedded document omitted>".to_owned();
    }
    if matches!(lower_name.as_str(), "srcset" | "imagesrcset" | "ping") {
        return "<candidate URLs omitted>".to_owned();
    }
    if matches!(
        lower_name.as_str(),
        "href"
            | "src"
            | "action"
            | "formaction"
            | "poster"
            | "xlink:href"
            | "background"
            | "cite"
            | "longdesc"
    ) {
        return diag_sanitize_url(trimmed);
    }
    let lower_value = trimmed.to_ascii_lowercase();
    if lower_value.starts_with("http://")
        || lower_value.starts_with("https://")
        || lower_value.starts_with("//")
        || lower_value.starts_with("data:")
        || lower_value.starts_with("javascript:")
        || lower_value.starts_with("blob:")
        || lower_value.starts_with("file:")
        || lower_value.starts_with("about:")
    {
        return diag_sanitize_url(trimmed);
    }
    diag_clip(&diag_scrub_urls(&clean), MAX_INSPECT_ATTRIBUTE_CHARS)
}

/// URL safe for inspect output: no userinfo, query or fragment; non-web schemes and malformed
/// absolute addresses never expose their raw text.
fn diag_sanitize_url(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return "about:blank".to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        let Ok(mut url) = url::Url::parse(&format!("https://{rest}")) else {
            return "<invalid URL>".to_owned();
        };
        if url.host_str().is_none_or(str::is_empty) {
            return "<invalid URL>".to_owned();
        }
        let _ = url.set_password(None);
        let _ = url.set_username("");
        url.set_query(None);
        url.set_fragment(None);
        let cleaned = url.as_str();
        let protocol_relative = cleaned.strip_prefix("https:").unwrap_or(cleaned);
        return diag_clip(protocol_relative, MAX_INSPECT_ATTRIBUTE_CHARS);
    }
    if let Ok(mut url) = url::Url::parse(trimmed) {
        if matches!(url.scheme(), "http" | "https") {
            let _ = url.set_password(None);
            let _ = url.set_username("");
            url.set_query(None);
            url.set_fragment(None);
            return diag_clip(url.as_str(), MAX_INSPECT_ATTRIBUTE_CHARS);
        }
        return "<non-web URL>".to_owned();
    }
    if diag_looks_like_absolute_url(trimmed)
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.contains('\\')
    {
        return "<invalid URL>".to_owned();
    }
    let bare = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    diag_clip(bare, MAX_INSPECT_ATTRIBUTE_CHARS)
}

fn diag_looks_like_absolute_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.contains("://")
        || lower.starts_with("data:")
        || lower.starts_with("javascript:")
        || lower.starts_with("blob:")
        || lower.starts_with("file:")
        || lower.starts_with("about:")
    {
        return true;
    }
    let Some((scheme, rest)) = lower.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && rest.chars().next().is_some_and(|c| !c.is_whitespace())
}

/// Replaces URLs embedded in a text or CSS value (plain web URLs and `url(...)`) with their
/// sanitized form, so inspect output never shows a private query, fragment or raw data URL.
fn diag_scrub_urls(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let lower = rest.to_ascii_lowercase();
        let token = [
            diag_find_url_token(&lower, "http://"),
            diag_find_url_token(&lower, "https://"),
            diag_find_url_token(&lower, "//"),
            diag_find_url_token(&lower, "data:"),
            diag_find_url_token(&lower, "javascript:"),
            diag_find_url_token(&lower, "blob:"),
            diag_find_url_token(&lower, "file:"),
            diag_find_url_token(&lower, "about:"),
        ]
        .into_iter()
        .flatten()
        .min();
        let css_url = lower.find("url(");
        let next = match (token, css_url) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let Some(index) = next else {
            result.push_str(rest);
            break;
        };
        result.push_str(&rest[..index]);
        if css_url == Some(index) && token != Some(index) {
            let Some(close_rel) = rest[index + 4..].find(')') else {
                result.push_str("url(<omitted>)");
                break;
            };
            let close = index + 4 + close_rel;
            let inner = rest[index + 4..close]
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim();
            result.push_str("url(");
            result.push_str(&diag_sanitize_url(inner));
            result.push(')');
            rest = &rest[close + 1..];
            continue;
        }
        let tail = &rest[index..];
        let end = tail
            .char_indices()
            .find(|(position, character)| {
                *position > 0
                    && (character.is_whitespace()
                        || matches!(character, '"' | '\'' | '<' | '>' | ')' | ']'))
            })
            .map_or(tail.len(), |(position, _)| position);
        result.push_str(&diag_sanitize_url(&tail[..end]));
        rest = &tail[end..];
    }
    result
}

fn diag_find_url_token(lower: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(position) = lower[from..].find(needle) {
        let index = from + position;
        let before_ok = index == 0
            || lower[..index]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | ':'));
        let after_ok = lower[index + needle.len()..]
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace());
        if before_ok && after_ok {
            return Some(index);
        }
        from = index + needle.len();
    }
    None
}

fn diag_captured_crop_matches(
    base64: &str,
    css_width: f64,
    css_height: f64,
    physical_width: f64,
    physical_height: f64,
) -> bool {
    let Some((width, height)) = diag_png_dimensions(base64) else {
        return false;
    };
    let width = f64::from(width);
    let height = f64::from(height);
    let matches = |wanted_width: f64, wanted_height: f64| {
        (width - wanted_width).abs() <= 1.0 && (height - wanted_height).abs() <= 1.0
    };
    matches(physical_width, physical_height) || matches(css_width, css_height)
}

fn diag_png_dimensions(base64: &str) -> Option<(u32, u32)> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64.trim())
        .ok()?;
    if bytes.len() < 24
        || bytes.get(..8) != Some(&b"\x89PNG\r\n\x1a\n"[..])
        || bytes.get(12..16) != Some(&b"IHDR"[..])
    {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn diag_clean(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || *character == '\n' || *character == '\t')
        .collect()
}

fn diag_clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let cut: String = text.chars().take(limit).collect();
    format!("{cut}…")
}

fn diag_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value:.3}")
    }
}

const INSPECT_ELEMENT: &str = r#"function() {
  if (!this || this.nodeType !== 1) return { error: "not an element" };
  const el = this;
  const rect = el.getBoundingClientRect();
  const style = window.getComputedStyle(el);
  const tag = String(el.tagName || el.nodeName || "").toLowerCase();
  const attrs = [];
  for (const attr of Array.from(el.attributes || []).slice(0, 60)) {
    attrs.push({ name: String(attr.name), value: String(attr.value).slice(0, 400) });
  }
  const names = ["display","visibility","opacity","position","z-index","box-sizing","overflow-x","overflow-y","width","height","margin-top","margin-right","margin-bottom","margin-left","padding-top","padding-right","padding-bottom","padding-left","border-top-width","border-right-width","border-bottom-width","border-left-width","border-top-style","border-top-color","border-radius","color","background-color","background-image","font-size","font-weight","font-family","line-height","text-align","flex-direction","justify-content","align-items","gap","grid-template-columns","transform","pointer-events","cursor"];
  const computed = {};
  for (const name of names) {
    const value = style.getPropertyValue(name);
    if (value) computed[name] = String(value).slice(0, 240);
  }
  const isField = ["input","textarea","select","option"].includes(tag);
  let text = "";
  if (!isField) {
    const raw = el.innerText !== undefined ? el.innerText : (el.textContent || "");
    text = String(raw).trim().slice(0, 500);
  }
  const state = {};
  if ("disabled" in el) state.disabled = Boolean(el.disabled);
  if ("checked" in el) state.checked = Boolean(el.checked);
  if ("readOnly" in el) state.readOnly = Boolean(el.readOnly);
  if ("hidden" in el) state.hidden = Boolean(el.hidden);
  if ("required" in el) state.required = Boolean(el.required);
  return {
    tag,
    rect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
    visible: rect.width > 0 && rect.height > 0 && style.display !== "none" && style.visibility !== "hidden",
    children: el.children ? el.children.length : 0,
    attributes: attrs,
    computed,
    text,
    state,
  };
}"#;

const ELEMENT_CAPTURE_RECT: &str = r#"function() {
  if (!this || this.nodeType !== 1) return { error: "not an element" };
  const rect = this.getBoundingClientRect();
  return {
    tag: String(this.tagName || this.nodeName || "").toLowerCase(),
    x: rect.left + window.scrollX,
    y: rect.top + window.scrollY,
    width: rect.width,
    height: rect.height,
  };
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_omits_private_url_components_in_attributes_and_css() {
        for address in [
            "https://user:private@app.test/icon?ticket=private#private",
            "//user:private@app.test/icon?ticket=private",
            "/icon?ticket=private#private",
            "data:text/plain,private",
        ] {
            let attr = diag_safe_attribute("href", address);
            let style = diag_scrub_urls(&format!("background: url('{address}')"));
            assert!(
                !attr.contains("private") && !style.contains("private"),
                "{attr} {style}"
            );
        }
        assert_eq!(
            diag_sanitize_url("https://app.test/icon?a=1"),
            "https://app.test/icon"
        );
    }

    #[test]
    fn fallback_refuses_a_whole_viewport_and_invalid_image_data() {
        use base64::Engine as _;
        let encoded = |w, h| {
            let mut data = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgba8(w, h)
                .write_to(&mut data, image::ImageFormat::Png)
                .unwrap();
            base64::engine::general_purpose::STANDARD.encode(data.into_inner())
        };
        let matches = |data: &str| diag_captured_crop_matches(data, 80.0, 20.0, 160.0, 40.0);
        assert!(matches(&encoded(80, 20)));
        assert!(matches(&encoded(160, 40)));
        assert!(!matches(&encoded(800, 600)));
        assert!(!matches("invalid"));
    }
}
