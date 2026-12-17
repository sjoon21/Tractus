#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

@interface TractusObjC : NSObject

// Quirk: Swift의 do/catch는 NSException을 잡지 못해 프로세스가 abort된다.
+ (BOOL)catching:(NS_NOESCAPE void (^)(void))block error:(NSError *_Nullable *_Nullable)error;

@end

NS_ASSUME_NONNULL_END
