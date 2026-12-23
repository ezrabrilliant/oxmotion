//! `measureText()` and `fitText()`: JS asks, and whoever lays the text out answers.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use oxmotion_core::{StyleValue, Warning};
use rquickjs::{Ctx, Function, Object};
use serde::Serialize;

use crate::loader::SharedRegistry;
use crate::stack::map_stack;

/// Measures text while the JS of a frame runs. Its messages can call the text `<Text>`: the
/// user sees the name of the function that they called.
pub trait TextMeasurer {
    /// The width and height of a `<Text>` with this style, if nothing around it limits it.
    fn measure(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        warnings: &mut Vec<Warning>,
    ) -> Result<(f64, f64), String>;

    /// The largest font size with which a `<Text>` with this style is at most `width` wide
    /// without wrapping, or 0.
    fn fit(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        width: f64,
        warnings: &mut Vec<Warning>,
    ) -> Result<f64, String>;
}

/// The measurer of an engine, which gets one only after the project has loaded: fonts are
/// known then.
pub(crate) type SharedMeasurer = Rc<RefCell<Option<Box<dyn TextMeasurer>>>>;

/// What `measureText()` returns.
#[derive(Serialize)]
struct TextSize {
    width: f64,
    height: f64,
}

/// `Measured` in text.ts.
#[derive(Serialize)]
#[serde(untagged)]
enum Measured<T> {
    Result { result: T, warnings: Vec<Warning> },
    Error { error: String },
}

/// Adds the functions that text.ts needs to `functions`.
pub(crate) fn add_functions<'js>(
    ctx: &Ctx<'js>,
    functions: &Object<'js>,
    measurer: &SharedMeasurer,
    registry: &SharedRegistry,
) -> rquickjs::Result<()> {
    let shared = Rc::clone(measurer);
    let measure = move |text: String, style: String| {
        ask(
            &shared,
            "measureText()",
            &style,
            |measurer, style, warnings| {
                let (width, height) = measurer.measure(&text, style, warnings)?;
                Ok(TextSize { width, height })
            },
        )
    };
    functions.set("measureText", Function::new(ctx.clone(), measure)?)?;

    let shared = Rc::clone(measurer);
    let fit = move |text: String, style: String, width: f64| {
        ask(&shared, "fitText()", &style, |measurer, style, warnings| {
            measurer.fit(&text, style, width, warnings)
        })
    };
    functions.set("fitText", Function::new(ctx.clone(), fit)?)?;

    let registry = registry.clone();
    let locate = move |stack: String| {
        let call = map_stack(&registry.borrow(), &stack).next();
        json(&call.map(|frame| frame.location))
    };
    functions.set("locate", Function::new(ctx.clone(), locate)?)?;
    Ok(())
}

/// Asks the measurer on behalf of `helper`, about a text whose style is given as JSON.
fn ask<T: Serialize>(
    measurer: &SharedMeasurer,
    helper: &str,
    style: &str,
    question: impl FnOnce(
        &mut dyn TextMeasurer,
        &BTreeMap<String, StyleValue>,
        &mut Vec<Warning>,
    ) -> Result<T, String>,
) -> String {
    let renamed = |message: &str| message.replacen("<Text>", helper, 1);
    let mut warnings = Vec::new();
    let result = match measurer.borrow_mut().as_deref_mut() {
        None => Err(format!("{helper} needs a renderer, which has the fonts")),
        Some(measurer) => serde_json::from_str(style)
            .map_err(|error| format!("invalid style: {error}"))
            .and_then(|style| question(measurer, &style, &mut warnings)),
    };
    json(&match result {
        Ok(result) => {
            for warning in &mut warnings {
                warning.message = renamed(&warning.message);
            }
            Measured::Result { result, warnings }
        }
        Err(error) => Measured::Error {
            error: renamed(&error),
        },
    })
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("plain data can be written as JSON")
}
