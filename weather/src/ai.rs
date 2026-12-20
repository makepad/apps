//! weather on the AI bus: the selected city's state and forecast, and a
//! change of the selected city. The standalone service and the module
//! executor answer the same tools on the same view. Every read names the
//! forecast's source (sample, live, stale or unavailable).

use crate::model::{search_cities, City, ForecastCache, WeatherState, SAMPLE_NOTE};
use crate::view::WeatherView;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};
use makepad_widgets::Cx;

/// The manifest shared by the standalone service and the module executor.
pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "weather",
        "Weather",
        "The forecast on screen for the selected city. Always tell the person its source and age. Sample forecasts are generated on the device and are not real weather.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The selected city, saved cities, temperature unit, forecast source and current conditions.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "forecast",
        "Daily highs, lows, conditions and rain chance for the selected city, with the forecast's source. Temperatures are in Celsius.",
        r#"{"type":"object","properties":{"days":{"type":"integer","minimum":1,"maximum":10}},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "set_location",
        "Show another city from the built-in catalogue, adding it to the saved cities.",
        r#"{"type":"object","properties":{"city":{"type":"string","minLength":1,"maxLength":64}},"required":["city"],"additionalProperties":false}"#,
        Risk::Act,
    ))
}

/// Answer one call against the view on screen.
pub fn execute(cx: &mut Cx, view: &mut WeatherView, call: &ServiceCall) -> ToolResult {
    if call.tool != "set_location" {
        let (state, cache) = view.ai_data();
        return answer(state, cache, call);
    }
    match requested_city(&call.args) {
        Err(error) => ToolResult::refused(&call.call_id, error),
        Ok(city) => {
            if view.ai_select_city(cx, city) {
                let (state, cache) = view.ai_data();
                ToolResult::ok(&call.call_id, cache.summary.clone(), "location changed")
                    .with_data(state_value(state, cache).to_json())
            } else {
                ToolResult::failed(&call.call_id, "the saved city list is full; remove a city first")
            }
        }
    }
}

/// The read tools, over the same snapshot both faces draw.
pub(crate) fn answer(state: &WeatherState, cache: &ForecastCache, call: &ServiceCall) -> ToolResult {
    match call.tool.as_str() {
        "state" => match object_args(&call.args, &[]) {
            Ok(_) => ToolResult::ok(&call.call_id, cache.summary.clone(), "")
                .with_data(state_value(state, cache).to_json()),
            Err(error) => ToolResult::refused(&call.call_id, error),
        },
        "forecast" => {
            let fields = match object_args(&call.args, &["days"]) {
                Ok(fields) => fields,
                Err(error) => return ToolResult::refused(&call.call_id, error),
            };
            let count = match fields.first() {
                None => 10,
                Some((_, Value::Int(n))) if (1..=10).contains(n) => *n as usize,
                Some(_) => return ToolResult::refused(&call.call_id, "days must be an integer from 1 to 10"),
            };
            let days = cache.forecast.days().into_iter().take(count).map(|day| {
                json::obj(vec![
                    ("date", json::s(day.date)),
                    ("weekday", json::s(day.weekday)),
                    ("condition", day.code.map_or(Value::Null, |code| json::s(crate::model::describe(code)))),
                    ("high_c", number(day.high)),
                    ("low_c", number(day.low)),
                    ("rain_chance_percent", number(day.precip_chance)),
                ])
            }).collect();
            let data = json::obj(vec![
                ("city", json::s(state.city().name)),
                ("source", json::s(&cache.badge)),
                ("note", json::s(cache.footer())),
                ("sample", Value::Bool(cache.footer() == SAMPLE_NOTE)),
                ("days", Value::Arr(days)),
            ]).to_json();
            ToolResult::ok(&call.call_id, data.clone(), cache.badge.clone()).with_data(data)
        }
        other => ToolResult::refused(
            &call.call_id,
            format!("unknown tool `{other}`; this app has `state`, `forecast` and `set_location`"),
        ),
    }
}

fn state_value(state: &WeatherState, cache: &ForecastCache) -> Value {
    let city = state.city();
    let current = &cache.forecast.current;
    json::obj(vec![
        ("city", json::s(city.name)),
        ("country", json::s(city.country)),
        ("unit", json::s(state.unit.label())),
        ("saved_cities", Value::Arr(state.cities.iter().map(|c| json::s(c.name)).collect())),
        ("source", json::s(&cache.badge)),
        ("note", json::s(cache.footer())),
        ("sample", Value::Bool(cache.footer() == SAMPLE_NOTE)),
        ("condition", json::s(cache.forecast.condition())),
        ("temperature_c", number(current.temperature_2m)),
        ("humidity_percent", number(current.relative_humidity_2m)),
        ("wind_kmh", number(current.wind_speed_10m)),
    ])
}

fn number(value: Option<f64>) -> Value {
    value.filter(|v| v.is_finite()).map_or(Value::Null, Value::F64)
}

/// The catalogue city a `set_location` call means: an exact name wins,
/// otherwise the search must find exactly one.
fn requested_city(args: &str) -> Result<City, String> {
    let fields = object_args(args, &["city"])?;
    let query = fields.first().and_then(|(_, v)| v.as_str()).map(str::trim).unwrap_or("");
    if query.is_empty() || query.len() > 64 {
        return Err("city must be a name of 1 to 64 bytes".into());
    }
    let found = search_cities(query);
    if let Some(city) = found.iter().find(|c| c.name.eq_ignore_ascii_case(query)) {
        return Ok(*city);
    }
    match found.as_slice() {
        [city] => Ok(*city),
        [] => Err(format!("no city matches `{query}`")),
        many => Err(format!(
            "`{query}` matches several cities: {}",
            many.iter().take(8).map(|c| c.name).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn object_args(args: &str, allowed: &[&str]) -> Result<Vec<(String, Value)>, String> {
    let fields = match json::parse(args.as_bytes()) {
        Ok(Value::Obj(fields)) => fields,
        Ok(_) => return Err("tool arguments must be a JSON object".into()),
        Err(error) => return Err(format!("invalid tool arguments: {error}")),
    };
    if let Some((key, _)) = fields.iter().find(|(key, _)| !allowed.contains(&key.as_str())) {
        return Err(format!("unknown argument `{key}`"));
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_ai_services::wire::ToolOutcome;

    fn call(tool: &str, args: &str) -> ServiceCall {
        ServiceCall {
            call_id: "c1".into(),
            tool: tool.into(),
            args: args.into(),
            caller: None,
            origin: makepad_ai_services::CallOrigin::Conversation,
        }
    }

    #[test]
    fn manifest_has_two_reads_and_one_act() {
        let m = manifest();
        m.validate().unwrap();
        assert_eq!(m.id, "weather");
        let tools: Vec<_> = m.tools.iter().map(|t| (t.name.as_str(), t.risk)).collect();
        assert_eq!(tools, [("state", Risk::Read), ("forecast", Risk::Read), ("set_location", Risk::Act)]);
    }

    #[test]
    fn reads_keep_sample_provenance_and_refuse_bad_arguments() {
        let state = WeatherState::default();
        let mut cache = ForecastCache::default();
        cache.refresh(&state, 1_788_955_200);
        let now = answer(&state, &cache, &call("state", "{}"));
        assert_eq!(now.outcome, ToolOutcome::Ok);
        assert!(now.data.contains(r#""sample":true"#) && now.data.contains("Sample Forecast"));
        let ahead = answer(&state, &cache, &call("forecast", r#"{"days":3}"#));
        let data = json::parse(ahead.data.as_bytes()).unwrap();
        assert_eq!(data.get("days").and_then(Value::as_arr).map(|d| d.len()), Some(3));
        assert_eq!(data.get("sample").and_then(Value::as_bool), Some(true));
        for args in [r#"{"days":0}"#, r#"{"days":11}"#, r#"{"x":1}"#, "[]"] {
            assert_eq!(answer(&state, &cache, &call("forecast", args)).outcome, ToolOutcome::Refused, "{args}");
        }
    }

    #[test]
    fn a_location_must_name_one_catalogue_city() {
        assert_eq!(requested_city(r#"{"city":"amsterdam"}"#).unwrap().name, "Amsterdam");
        assert!(requested_city(r#"{"city":"Atlantis"}"#).is_err());
        assert!(requested_city(r#"{"city":"  "}"#).is_err());
        assert!(requested_city(r#"{"city":"a","lat":1}"#).is_err());
    }
}
