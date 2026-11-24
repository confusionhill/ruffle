use ruffle_core::context::UpdateContext;
use ruffle_core::external::{ExternalInterfaceProvider, Value as ExternalValue};
use url::Url;

pub struct DesktopExternalInterfaceProvider {
    pub spoof_url: Option<Url>,
    #[cfg(feature = "lucent")]
    pub lucent_state: Option<crate::lucent::SharedLucentState>,
}

fn is_location_href(code: &str) -> bool {
    matches!(
        code,
        "document.location.href" | "window.location.href" | "top.location.href"
    )
}

impl ExternalInterfaceProvider for DesktopExternalInterfaceProvider {
    fn call_method(
        &self,
        _context: &mut UpdateContext<'_>,
        name: &str,
        args: &[ExternalValue],
    ) -> ExternalValue {
        if let Some(ref url) = self.spoof_url
            // Check for e.g. "window.location.href.toString"
            && let Some(name) = name.strip_suffix(".toString")
            && is_location_href(name)
        {
            return url.to_string().into();
        }

        if name == "eval" {
            if let Some(ref url) = self.spoof_url
                && let [ExternalValue::String(code)] = args
                && is_location_href(code)
            {
                return ExternalValue::String(url.to_string());
            }

            tracing::warn!("Trying to call eval with ExternalInterface: {args:?}");
            return ExternalValue::Undefined;
        }

        #[cfg(feature = "lucent")]
        if let Some(ref state) = self.lucent_state
            && let Ok(mut guard) = state.lock()
        {
            let json_args: Vec<serde_json::Value> = args
                .iter()
                .map(crate::lucent::bridge::external_value_to_json)
                .collect();
            guard.handle_external_call(name, &json_args);
            return ExternalValue::Undefined;
        }

        tracing::warn!("Trying to call unknown ExternalInterface method: {name}");
        ExternalValue::Undefined
    }

    fn on_callback_available(&self, _name: &str) {}

    fn get_id(&self) -> Option<String> {
        None
    }
}
