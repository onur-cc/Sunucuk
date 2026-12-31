<?php
// Sunucuk: Adminer refuses empty passwords by default; this local-only wrapper allows them.
if (!in_array($_SERVER['REMOTE_ADDR'] ?? '', ['127.0.0.1', '::1'], true) || isset($_SERVER['HTTP_X_FORWARDED_FOR'])
    || !preg_match('/^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/i', $_SERVER['HTTP_HOST'] ?? '')) {
    http_response_code(403);
    exit;
}
function adminer_object() {
    $base = class_exists('Adminer\Adminer') ? 'Adminer\Adminer' : 'Adminer';
    if (!class_exists('SunucukAdminerBase', false)) {
        class_alias($base, 'SunucukAdminerBase');
    }
    return new class extends SunucukAdminerBase {
        function login($login, $password) {
            return true;
        }
    };
}
if (!$_GET && !$_POST) {
    header('Location: ?server=127.0.0.1%3A{{PORT}}&username=root');
    exit;
}
include '{{ADMINER}}';
