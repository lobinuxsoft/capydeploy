//! Wrapper injection into Steam launch options. Platform-independent: the
//! Hub drives it through an SSH tunnel as well.

use capydeploy_steam::CefClient;

/// Builds the wrapper prefix for launch options.
pub(crate) fn wrapper_prefix(script_path: &str, app_id: u32) -> String {
    format!("{script_path} {app_id} ")
}

/// Injects the wrapper script into Steam launch options via `client`.
pub async fn inject_wrapper(
    client: &CefClient,
    app_id: u32,
    script_path: &str,
) -> Result<(), String> {
    let prefix = wrapper_prefix(script_path, app_id);

    // Read current launch options.
    let current = read_launch_options(client, app_id).await?;

    // Check if wrapper is already injected.
    if current.contains(&prefix) {
        tracing::debug!(app_id, "wrapper already present in launch options");
        return Ok(());
    }

    // Prepend wrapper to existing options, preserving %command%.
    let new_options = if current.is_empty() {
        format!("{prefix}%command%")
    } else {
        format!("{prefix}{current}")
    };

    set_launch_options(client, app_id, &new_options).await?;
    tracing::debug!(app_id, options = %new_options, "wrapper injected");

    Ok(())
}

/// Strips the wrapper script from Steam launch options via `client`.
pub async fn strip_wrapper(
    client: &CefClient,
    app_id: u32,
    script_path: &str,
) -> Result<(), String> {
    let prefix = wrapper_prefix(script_path, app_id);

    let current = read_launch_options(client, app_id).await?;

    if !current.contains(&prefix) {
        tracing::debug!(app_id, "wrapper not present in launch options");
        return Ok(());
    }

    let new_options = current.replace(&prefix, "");
    set_launch_options(client, app_id, &new_options).await?;
    tracing::debug!(app_id, options = %new_options, "wrapper stripped");

    Ok(())
}

/// Reads current launch options for an app via CEF.
async fn read_launch_options(client: &CefClient, app_id: u32) -> Result<String, String> {
    let js = format!(
        r#"(async () => {{
            const details = await SteamClient.Apps.GetLaunchOptionsForApp({app_id});
            return details || "";
        }})()"#
    );

    let result = client
        .evaluate(&js)
        .await
        .map_err(|e| format!("failed to read launch options for {app_id}: {e}"))?;

    Ok(result.as_str().unwrap_or("").to_string())
}

/// Sets launch options for an app via CEF.
async fn set_launch_options(client: &CefClient, app_id: u32, options: &str) -> Result<(), String> {
    let escaped = serde_json::to_string(options).unwrap_or_else(|_| "\"\"".to_string());
    let js = format!("SteamClient.Apps.SetShortcutLaunchOptions({app_id}, {escaped})");

    client
        .evaluate_void(&js)
        .await
        .map_err(|e| format!("failed to set launch options for {app_id}: {e}"))?;

    Ok(())
}
