// Only linked into the isolated identity. Never use the legacy file-based keychain:
// its authorization prompts cannot be suppressed with a per-request LAContext.
#import <Foundation/Foundation.h>
#import <LocalAuthentication/LocalAuthentication.h>
#import <Security/Security.h>

enum { Preflight, Add, Present, Read, Remove };

static NSString *testGroup(NSString *bundle) {
    SecTaskRef task = SecTaskCreateFromSelf(NULL);
    if (!task) return nil;
    id team = CFBridgingRelease(SecTaskCopyValueForEntitlement(task, CFSTR("com.apple.developer.team-identifier"), NULL));
    id app = CFBridgingRelease(SecTaskCopyValueForEntitlement(task, CFSTR("com.apple.application-identifier"), NULL));
    CFRelease(task);
    if (![team isKindOfClass:NSString.class] || ![team length] || ![app isKindOfClass:NSString.class]) return nil;
    return [app isEqualToString:[NSString stringWithFormat:@"%@.%@", team, bundle]] ? app : nil;
}

// Return a byte count or a negative OSStatus. No UI, logging, broad queries or updates.
int32_t nervbot_test_item(uint8_t op, const char *bundle, const char *service,
                          const char *account, const char *owner, const uint8_t *input,
                          size_t size, uint8_t *out, size_t capacity) {
    @autoreleasepool {
        NSString *group = testGroup(@(bundle));
        if (!group) return errSecMissingEntitlement;
        if (op == Preflight) return 0;
        if (!size || !capacity || !*owner || !*account || op > Remove) return errSecParam;
        LAContext *context = [LAContext new];
        context.interactionNotAllowed = YES;
        if (!context.interactionNotAllowed) return errSecInteractionNotAllowed;
        NSMutableDictionary *query = [@{
            (id)kSecUseDataProtectionKeychain: @YES,
            (id)kSecUseAuthenticationContext: context,
            (id)kSecAttrAccessGroup: group,
            (id)kSecClass: (id)kSecClassGenericPassword,
            (id)kSecAttrService: @(service),
            (id)kSecAttrAccount: @(account),
            (id)kSecAttrGeneric: [@(owner) dataUsingEncoding:NSUTF8StringEncoding],
            (id)kSecAttrSynchronizable: @NO,
        } mutableCopy];
        NSData *data = [NSData dataWithBytes:input length:size];
        CFTypeRef result = NULL;
        OSStatus status;
        if (op == Add) {
            query[(id)kSecAttrAccessible] = (id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
            query[(id)kSecValueData] = data;
            query[(id)kSecReturnPersistentRef] = @YES;
            status = SecItemAdd((__bridge CFDictionaryRef)query, &result);
        } else {
            query[(id)kSecValuePersistentRef] = data;
            NSMutableDictionary *check = [query mutableCopy];
            check[(id)kSecReturnAttributes] = @YES;
            check[(id)kSecReturnPersistentRef] = @YES;
            status = SecItemCopyMatching((__bridge CFDictionaryRef)check, &result);
            NSDictionary *attrs = CFBridgingRelease(result);
            if (op == Present && status == errSecItemNotFound) { out[0] = 0; return 1; }
            if (status) return status;
            if (![attrs isKindOfClass:NSDictionary.class]) return errSecDecode;
            for (id key in @[(id)kSecAttrService, (id)kSecAttrAccount, (id)kSecAttrGeneric,
                             (id)kSecAttrAccessGroup, (id)kSecValuePersistentRef]) {
                if (![attrs[key] isEqual:query[key]]) return errSecDecode;
            }
            if (op == Present) { out[0] = 1; return 1; }
            if (op == Remove) return SecItemDelete((__bridge CFDictionaryRef)query);
            result = NULL;
            query[(id)kSecReturnData] = @YES;
            status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        }
        NSData *value = CFBridgingRelease(result);
        if (status) return status;
        if (![value isKindOfClass:NSData.class] || !value.length || value.length > capacity) return errSecDecode;
        memcpy(out, value.bytes, value.length);
        return (int32_t)value.length;
    }
}
