fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&[
                "edition", "select_server",
                "diagnosticar_bandeja", "restore_session", "login", "verify_mfa",
                "switch_account", "logout",
                "desktop_settings", "set_autostart", "enable_alerts", "configure_alerts",
                "quit_app", "update_status", "install_update",
                "list_conversations", "list_inboxes", "conversation_detail", "contact_history", "rename_contact",
                "mark_seen", "conversation_messages", "send_message", "react_message", "delete_message", "start_cable", "stop_cable",
                "begin_upload", "upload_chunk", "cancel_upload", "download_attachment", "save_attachment",
                "download_avatar",
                "open_video", "close_video",
                "assignment_options", "change_conversation", "canned_responses",
                "checkpoint", "unread_notifications",
            ])),
    )
    .expect("não foi possível configurar o aplicativo");
}
