/// The TypeScript declaration files of the module "oxmotion", as pairs of a file name and its
/// content, for editors. `index.d.ts` is "oxmotion" and `jsx-runtime.d.ts` is
/// "oxmotion/jsx-runtime"; the others belong to them.
pub fn type_declarations() -> Vec<(String, String)> {
    let mut files = oxmotion_js::type_declarations();
    files.push(("style.d.ts".into(), oxmotion_scene::style_declarations()));
    files
}
